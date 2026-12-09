//! Generates the canonical Round36 authoring-only application catalog.
//!
//! This binary assembles and admits assets through the in-process SessionManager
//! RPC surface. It never starts a run, enables a worker, or executes a tool.

#![forbid(unsafe_code)]

use af_composition::{AuthoringProject, SessionManager};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const VERSION: &str = "1.0.0";
const COMMON_SKILL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/applications/common/round27-local-skill-1.0.0.skill.json"
));
const PROJECT_NAMES: &[&str] = &["app-a-research", "app-b-team", "app-c-persistent-agent"];

struct Rpc {
    manager: SessionManager,
    sequence: u64,
}

impl Rpc {
    fn load(project_root: &Path) -> Result<Self, String> {
        let mut manager = SessionManager::load().map_err(|error| error.to_string())?;
        manager
            .set_project_root(project_root)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            manager,
            sequence: 0,
        })
    }

    fn call(&mut self, op: &str, params: Value) -> Result<Value, String> {
        self.sequence += 1;
        let params = serde_json::to_value(params).map_err(|error| error.to_string())?;
        let request = json!({
            "request_id": format!("round36-catalog-{:04}", self.sequence),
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

    fn shutdown(&mut self) -> Result<Value, String> {
        self.manager.shutdown();
        if !self.manager.is_closed() {
            return Err("SessionManager did not enter the closed state".to_owned());
        }
        let summary = self
            .manager
            .last_shutdown_summary()
            .cloned()
            .ok_or_else(|| "SessionManager did not publish a shutdown summary".to_owned())?;
        if let Some(sessions) = summary["sessions"].as_array() {
            for session in sessions {
                let status = session["status"].as_str().unwrap_or("");
                if status != "closed" && status != "already_closed" {
                    return Err(format!(
                        "session resource shutdown was not clean: {session}"
                    ));
                }
            }
        }
        let worker = &summary["worker_facility"];
        if !worker.is_null() && worker["fully_shutdown"] != true {
            return Err(format!(
                "worker facility did not shut down cleanly: {worker}"
            ));
        }
        Ok(summary)
    }
}

impl Drop for Rpc {
    fn drop(&mut self) {
        if !self.manager.is_closed() {
            self.manager.shutdown();
        }
    }
}

#[derive(Clone)]
struct AgentSpec {
    harness: Value,
    agent_id: &'static str,
    instance_name: &'static str,
    profile_component: &'static str,
    model_adapter: Option<&'static str>,
    /// `(profile_id, default_tool, args_template)`. An empty `args_template`
    /// keeps the historical pass-through tool arguments.
    profile: Option<(&'static str, &'static str, String)>,
    tool_pin: Option<(&'static str, &'static str)>,
}

struct AgentRecord {
    instance_id: String,
    definition_digest: String,
    profile_seal_digest: String,
}

struct Blueprint {
    name: &'static str,
    profile_id: &'static str,
    model_budget: u64,
    tool_budget: u64,
    agents: Vec<AgentSpec>,
    additional_harnesses: Vec<Value>,
    additional_orchestrations: Vec<Value>,
    orchestration: Value,
    run_details: Value,
    readme: String,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("catalog_error={error}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut editor_root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/editor"));
    let mut only = None;
    let mut replace = false;
    let mut index = 0usize;
    while index < args.len() {
        match args[index].as_str() {
            "--editor-root" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--editor-root requires a path".to_owned())?;
                editor_root = PathBuf::from(value);
            }
            "--only" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--only requires a canonical project name".to_owned())?;
                if !PROJECT_NAMES.contains(&value.as_str()) {
                    return Err(format!("unknown canonical project {value}"));
                }
                only = Some(value.clone());
            }
            "--replace" => replace = true,
            other => {
                return Err(format!(
                    "unknown argument {other}; usage: af-application-catalog [--editor-root PATH] [--only PROJECT] [--replace]"
                ));
            }
        }
        index += 1;
    }
    if !editor_root.is_dir() {
        return Err(format!(
            "editor root is not a directory: {}",
            editor_root.display()
        ));
    }
    let apps_root = editor_root.join("apps");
    fs::create_dir_all(&apps_root).map_err(|error| format!("create apps root: {error}"))?;
    let selected = only
        .as_ref()
        .map_or_else(|| PROJECT_NAMES.to_vec(), |name| vec![name.as_str()]);
    for name in &selected {
        let project_dir = apps_root.join(name);
        let readmit_dir = apps_root.join(format!("{name}-readmit-check"));
        let root_bundle = editor_root.join(format!("{name}.project.json"));
        if replace {
            remove_if_exists(&project_dir)?;
            remove_if_exists(&readmit_dir)?;
            remove_if_exists(&root_bundle)?;
        }
        if project_dir.exists() || readmit_dir.exists() || root_bundle.exists() {
            return Err(format!(
                "output for {name} already exists; use --replace to regenerate canonical files"
            ));
        }
    }

    let mut total_project_files = 0usize;
    let mut total_inline_assets = 0usize;
    for name in selected {
        let generated = generate_one(&editor_root, &apps_root, name)?;
        total_project_files += generated.0;
        total_inline_assets += generated.1;
    }
    println!(
        "catalog_generated projects={} project_files={} root_bundles={} inline_assets={} total_editor_files={}",
        if only.is_some() {
            1
        } else {
            PROJECT_NAMES.len()
        },
        total_project_files,
        if only.is_some() {
            1
        } else {
            PROJECT_NAMES.len()
        },
        total_inline_assets,
        total_project_files
            + if only.is_some() {
                1
            } else {
                PROJECT_NAMES.len()
            },
    );
    Ok(())
}

fn remove_if_exists(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|error| format!("remove {}: {error}", path.display()))
    } else {
        fs::remove_file(path).map_err(|error| format!("remove {}: {error}", path.display()))
    }
}

fn generate_one(
    editor_root: &Path,
    apps_root: &Path,
    name: &str,
) -> Result<(usize, usize), String> {
    let mut rpc = Rpc::load(apps_root)?;
    rpc.call(
        "session.create",
        json!({"session_id": name, "project_id": name}),
    )?;
    rpc.call("agent.registry.bootstrap", json!({"session_id": name}))?;
    register_local_adapters(&mut rpc, name)?;
    let pins = define_local_tools(&mut rpc, name)?;
    rpc.call(
        "studio.project.create",
        json!({"session_id": name, "name": name}),
    )?;
    save_asset(
        &mut rpc,
        name,
        "skill",
        "round27-local-skill-1.0.0",
        &serde_json::from_str::<Value>(COMMON_SKILL)
            .map_err(|error| format!("parse common skill: {error}"))?,
    )?;

    let blueprint = blueprint(&mut rpc, name)?;
    let custom_model = blueprint
        .agents
        .iter()
        .any(|agent| agent.model_adapter.is_some());
    let mut canonical_profile_digest = if custom_model {
        String::new()
    } else {
        let profile = profile_document(
            blueprint.profile_id,
            "react-model",
            "local-search",
            "",
            blueprint.model_budget,
            blueprint.tool_budget,
            true,
        );
        let registered_profile = rpc.call(
            "studio.profile.register",
            json!({"session_id": name, "profile": profile}),
        )?;
        required_string(&registered_profile, "profile_digest")?
    };

    let mut agent_records = Vec::new();
    let mut harness_pins = Vec::new();
    for agent in &blueprint.agents {
        if let Some((profile_id, default_tool, args_template)) = &agent.profile {
            let registered = rpc.call(
                "studio.profile.register",
                json!({
                    "session_id": name,
                    "profile": profile_document(
                        profile_id,
                        agent.model_adapter.unwrap_or("react-model"),
                        default_tool,
                        args_template.as_str(),
                        blueprint.model_budget,
                        blueprint.tool_budget,
                        false,
                    )
                }),
            )?;
            if *profile_id == blueprint.profile_id {
                canonical_profile_digest = required_string(&registered, "profile_digest")?;
            }
        }
        let harness_id = required_string(&agent.harness, "id")?;
        harness_pins.push(json!({
            "id": harness_id,
            "version": VERSION,
            "digest": AuthoringProject::asset_digest(&agent.harness.to_string()),
        }));
        let record = register_agent(&mut rpc, name, agent, blueprint.profile_id, &pins)?;
        agent_records.push((agent.agent_id, record));
    }
    for harness in &blueprint.additional_harnesses {
        let harness_id = required_string(harness, "id")?;
        harness_pins.push(json!({
            "id": harness_id,
            "version": VERSION,
            "digest": AuthoringProject::asset_digest(&harness.to_string()),
        }));
        save_compiled_harness(&mut rpc, name, harness)?;
    }

    let orchestration_id = required_string(&blueprint.orchestration, "id")?;
    let validated = rpc.call(
        "agent.orchestration.validate",
        json!({"session_id": name, "document": blueprint.orchestration}),
    )?;
    let orchestration_digest = required_string(&validated, "document_digest")?;
    let bound = rpc.call(
        "agent.orchestration.bind",
        json!({"session_id": name, "document": blueprint.orchestration}),
    )?;
    let binding_digest = required_string(&bound, "binding_digest")?;
    save_asset(
        &mut rpc,
        name,
        "orchestration",
        &orchestration_id,
        &blueprint.orchestration,
    )?;
    for document in &blueprint.additional_orchestrations {
        let id = required_string(document, "id")?;
        rpc.call(
            "agent.orchestration.validate",
            json!({"session_id": name, "document": document}),
        )?;
        rpc.call(
            "agent.orchestration.bind",
            json!({"session_id": name, "document": document}),
        )?;
        save_asset(&mut rpc, name, "orchestration", &id, document)?;
    }

    let saved_runtime = rpc.call(
        "studio.project.save_runtime",
        json!({"session_id": name, "name": name}),
    )?;
    let expected_runtime_assets = 3
        + usize::from(!custom_model)
        + blueprint
            .agents
            .iter()
            .filter(|agent| agent.profile.is_some())
            .count()
        + usize::from(custom_model);
    if saved_runtime["saved"].as_array().map_or(0, Vec::len) != expected_runtime_assets {
        return Err(format!(
            "{name}: expected three ToolDefinitions and {} Profile(s) from save_runtime: {saved_runtime}",
            expected_runtime_assets - 3
        ));
    }
    let mut run_config = json!({
        "format": "agentflow.run-configuration.experimental",
        "id": format!("{name}-run"),
        "version": VERSION,
        "orchestration": orchestration_id,
        "orchestration_digest": orchestration_digest,
        "orchestration_binding_digest": binding_digest,
        "profile_id": blueprint.profile_id,
        "profile_digest": canonical_profile_digest,
        "project": blueprint.name,
        "profile_seals": agent_records.iter().map(|(id, record)| json!({
            "agent": id,
            "instance_id": record.instance_id,
            "definition_digest": record.definition_digest,
            "profile_seal_digest": record.profile_seal_digest,
        })).collect::<Vec<_>>(),
        "harnesses": harness_pins,
        "entry_input": blueprint.orchestration["entry_task"],
        "local_tool_declarations": local_tool_declarations(),
        "portability": {
            "asset_paths": "project-relative",
            "absolute_paths": false,
            "external_services": false,
            "runtime_runs_included": false,
            "redeclare_local_implementations": true
        }
    });
    merge_object(
        &mut run_config,
        &blueprint.run_details,
        "run configuration details",
    )?;
    save_asset(
        &mut rpc,
        name,
        "run_config",
        &format!("{name}-run"),
        &run_config,
    )?;

    let exported = rpc.call(
        "studio.project.export",
        json!({"session_id": name, "name": name, "inline": true}),
    )?;
    let bundle = exported["bundle"].clone();
    let inline_assets = bundle["assets"].as_array().map_or(0, Vec::len);
    if inline_assets == 0 {
        return Err(format!("{name}: inline bundle contains no assets"));
    }
    let bundle_path = apps_root.join(name).join(format!("{name}.project.json"));
    write_json(&bundle_path, &bundle)?;
    let root_bundle_path = editor_root.join(format!("{name}.project.json"));
    write_json(&root_bundle_path, &bundle)?;
    fs::write(apps_root.join(name).join("README.md"), blueprint.readme)
        .map_err(|error| format!("write {name} README: {error}"))?;

    let readmit_session = format!("{name}-readmit");
    let readmit_result = (|| -> Result<usize, String> {
        rpc.call(
            "session.create",
            json!({"session_id": readmit_session, "project_id": name}),
        )?;
        rpc.call(
            "agent.registry.bootstrap",
            json!({"session_id": readmit_session}),
        )?;
        register_local_adapters(&mut rpc, &readmit_session)?;
        let restored = rpc.call(
            "studio.project.restore",
            json!({
                "session_id": readmit_session,
                "name": name,
                "local_tools": local_tool_declarations(),
            }),
        )?;
        if restored["runtime_runs_restored"] != false {
            return Err(format!(
                "{name}: restore unexpectedly restored runtime runs"
            ));
        }
        rpc.call(
            "agent.orchestration.bind",
            json!({"session_id": readmit_session, "document": blueprint.orchestration}),
        )?;
        Ok(restored["agents"].as_array().map_or(0, Vec::len))
    })();
    let close_result = rpc.call("session.close", json!({"session_id": readmit_session}));
    let readmit_agents = readmit_result?;
    close_result?;
    if readmit_agents != blueprint.agents.len() {
        return Err(format!(
            "{name}: re-admission restored {readmit_agents} agents, expected {}",
            blueprint.agents.len()
        ));
    }
    let sessions = rpc.call("session.list", json!({}))?;
    if sessions["sessions"].as_array().is_some_and(|rows| {
        rows.iter()
            .any(|row| row["runs"].as_u64().unwrap_or(1) != 0)
    }) {
        return Err(format!("{name}: generation unexpectedly created a run"));
    }
    let shutdown = rpc.shutdown()?;
    let project_files = count_files(&apps_root.join(name))?;
    println!(
        "project={} files={} inline_assets={} agents={} readmit_agents={} runs=0 shutdown_sessions={} root_bundle={}",
        name,
        project_files,
        inline_assets,
        blueprint.agents.len(),
        readmit_agents,
        shutdown["sessions"].as_array().map_or(0, Vec::len),
        root_bundle_path.display(),
    );
    Ok((project_files, inline_assets))
}

fn register_local_adapters(rpc: &mut Rpc, session: &str) -> Result<(), String> {
    for declaration in local_tool_declarations() {
        rpc.call(
            "studio.tool.local.register",
            json!({
                "session_id": session,
                "adapter_id": declaration["adapter_id"],
                "version": declaration["version"],
                "operation": declaration["operation"],
                "result_cap": declaration["result_cap"],
            }),
        )?;
    }
    Ok(())
}

fn local_tool_declarations() -> Vec<Value> {
    vec![
        json!({"adapter_id": "local-search", "version": VERSION, "operation": "local-text-search@1", "result_cap": 128}),
        json!({"adapter_id": "local-json", "version": VERSION, "operation": "local-json-transform@1", "result_cap": 128}),
        json!({"adapter_id": "local-validate", "version": VERSION, "operation": "local-validate-compare@1", "result_cap": 128}),
    ]
}

fn define_local_tools(rpc: &mut Rpc, session: &str) -> Result<BTreeMap<String, Value>, String> {
    let documents = vec![
        json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-search", "version": VERSION,
            "implementation_id": "local-search", "implementation_version": VERSION,
            "params": [
                {"name": "text", "value_type": "string", "required": true, "max_bytes": 60000},
                {"name": "query", "value_type": "string", "required": true, "max_bytes": 1024},
                {"name": "ignore_case", "value_type": "bool", "required": false, "max_bytes": 8},
                {"name": "max_results", "value_type": "int64", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"], "side_effect": "pure",
            "max_request_bytes": 60000, "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit", "adapter_timeout", "adapter_cancelled"],
            "max_execution_ms": 1000
        }),
        json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-json", "version": VERSION,
            "implementation_id": "local-json", "implementation_version": VERSION,
            "params": [
                {"name": "document", "value_type": "string", "required": true, "max_bytes": 60000},
                {"name": "path", "value_type": "string", "required": false, "max_bytes": 256},
                {"name": "where", "value_type": "string", "required": false, "max_bytes": 1024},
                {"name": "select", "value_type": "string", "required": false, "max_bytes": 1024},
                {"name": "max_results", "value_type": "int64", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"], "side_effect": "pure",
            "max_request_bytes": 60000, "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
            "max_execution_ms": 1000
        }),
        json!({
            "format": "agentflow.tool-definition.experimental",
            "tool_id": "local-validate", "version": VERSION,
            "implementation_id": "local-validate", "implementation_version": VERSION,
            "params": [
                {"name": "left", "value_type": "string", "required": true, "max_bytes": 30000},
                {"name": "right", "value_type": "string", "required": true, "max_bytes": 30000},
                {"name": "parse_json", "value_type": "bool", "required": false, "max_bytes": 8},
                {"name": "required", "value_type": "string", "required": false, "max_bytes": 2048},
                {"name": "expect_equal", "value_type": "bool", "required": false, "max_bytes": 8}
            ],
            "returns": {"value_type": "string", "max_bytes": 60000},
            "capabilities": ["local_data_read"], "side_effect": "pure",
            "max_request_bytes": 60000, "host_binding": "in-process-worker",
            "failure_types": ["adapter_bad_parameters", "adapter_output_limit"],
            "max_execution_ms": 1000
        }),
    ];
    let mut pins = BTreeMap::new();
    for document in documents {
        let response = rpc.call(
            "extension.tool.define",
            json!({"session_id": session, "tool": document}),
        )?;
        let tool_id = required_string(&response, "tool_id")?;
        pins.insert(
            tool_id.clone(),
            json!({
                "tool_id": tool_id,
                "version": required_string(&response, "version")?,
                "definition_digest": required_string(&response, "definition_digest")?,
            }),
        );
    }
    Ok(pins)
}

#[allow(clippy::too_many_arguments)]
fn profile_document(
    profile_id: &str,
    implementation_id: &str,
    default_tool: &str,
    args_template: &str,
    model_budget: u64,
    tool_budget: u64,
    shared_catalog: bool,
) -> Value {
    let mut config = json!({"default_tool": default_tool, "final_on_observation": "true"});
    if !args_template.is_empty() {
        config["args_template"] = json!(args_template);
    }
    json!({
        "format": "agentflow.adapter-profile.experimental",
        "profile_id": profile_id,
        "profile_version": VERSION,
        "implementation_id": implementation_id,
        "implementation_version": VERSION,
        "kind": "model",
        "config": config,
        "tool_catalog": if shared_catalog {
            json!(["local-search", "local-json", "local-validate"])
        } else {
            json!([default_tool])
        },
        "tool_call_limit": tool_budget,
        "prompt_template": "task={task}\nobs={observation}",
        "context_fields": ["task", "observation"],
        "input_type": "string",
        "output_type": "string",
        "failure_types": ["capability"],
        "model_budget": model_budget,
        "tool_budget": tool_budget
    })
}

fn register_agent(
    rpc: &mut Rpc,
    session: &str,
    spec: &AgentSpec,
    profile_id: &str,
    pins: &BTreeMap<String, Value>,
) -> Result<AgentRecord, String> {
    let assembled = rpc.call(
        "studio.harness.assemble",
        json!({"session_id": session, "document": spec.harness}),
    )?;
    let harness_id = required_string(&spec.harness, "id")?;
    save_asset(rpc, session, "harness", &harness_id, &spec.harness)?;
    save_asset(
        rpc,
        session,
        "workflow",
        &harness_id,
        &assembled["document"],
    )?;
    let mut bindings = bindings_of(&assembled)?;
    if let Some(model_adapter) = spec.model_adapter {
        for binding in &mut bindings {
            if binding["role"] == "agent" {
                binding["adapter_id"] = json!(model_adapter);
            }
        }
    }
    let mut tool_pins = Map::new();
    if let Some((component, tool_id)) = spec.tool_pin {
        let pin = pins
            .get(tool_id)
            .ok_or_else(|| format!("missing exact ToolDefinition pin for {tool_id}"))?;
        tool_pins.insert(component.to_owned(), pin.clone());
    }
    let capabilities = if spec.tool_pin.is_some() {
        json!(["local-deterministic", "local_data_read"])
    } else {
        json!(["local-deterministic"])
    };
    let registered = rpc.call(
        "agent.definition.register",
        json!({
            "session_id": session,
            "id": spec.agent_id,
            "version": VERSION,
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings,
            "capabilities": capabilities,
            "tool_pins": tool_pins,
        }),
    )?;
    let definition_digest = required_string(&registered, "definition_digest")?;
    let instance = rpc.call(
        "agent.instantiate",
        json!({
            "session_id": session,
            "definition": spec.agent_id,
            "version": VERSION,
            "name": spec.instance_name,
        }),
    )?;
    let instance_id = required_string(&instance, "instance_id")?;
    let selected_profile_id = spec.profile.as_ref().map_or(profile_id, |row| row.0);
    let profiles = json!([{
        "component": spec.profile_component,
        "profile_id": selected_profile_id,
        "profile_version": VERSION,
    }]);
    let sealed = rpc.call(
        "studio.instance.seal",
        json!({
            "session_id": session,
            "instance_id": instance_id,
            "profiles": profiles,
        }),
    )?;
    let profile_seal_digest = required_string(&sealed, "profile_digest")?;
    let agent_asset = json!({
        "format": "agentflow.agent-asset.experimental",
        "id": spec.agent_id,
        "version": VERSION,
        "harness": harness_id,
        "harness_version": VERSION,
        "task_input": "task",
        "result_output": "answer",
        "bindings": bindings,
        "profiles": profiles,
        "instance_name": spec.instance_name,
        "required_capabilities": if spec.tool_pin.is_some() { json!(["local_data_read"]) } else { json!([]) },
        "capabilities": capabilities,
        "tool_pins": tool_pins,
        "definition_digest": definition_digest,
        "profile_digest": profile_seal_digest,
        "invocation_policy_digest": required_string(&assembled, "invocation_policy_digest")?,
        "skill_catalog": [],
        "workflow": assembled["document"],
    });
    save_asset(rpc, session, "agent", spec.agent_id, &agent_asset)?;
    Ok(AgentRecord {
        instance_id,
        definition_digest,
        profile_seal_digest,
    })
}

fn save_compiled_harness(rpc: &mut Rpc, session: &str, harness: &Value) -> Result<(), String> {
    let assembled = rpc.call(
        "studio.harness.assemble",
        json!({"session_id": session, "document": harness}),
    )?;
    let harness_id = required_string(harness, "id")?;
    save_asset(rpc, session, "harness", &harness_id, harness)?;
    save_asset(
        rpc,
        session,
        "workflow",
        &harness_id,
        &assembled["document"],
    )?;
    Ok(())
}

fn bindings_of(assembled: &Value) -> Result<Vec<Value>, String> {
    let rows = assembled["implementation_bindings"]
        .as_array()
        .ok_or_else(|| "assembled harness lacks implementation bindings".to_owned())?;
    let mut unique = BTreeMap::new();
    for row in rows {
        let component = required_string(row, "component")?;
        unique.insert(
            component.clone(),
            json!({
                "component": component,
                "adapter_id": required_string(row, "implementation_id")?,
                "role": required_string(row, "role")?,
            }),
        );
    }
    Ok(unique.into_values().collect())
}

fn save_asset(
    rpc: &mut Rpc,
    session: &str,
    kind: &str,
    asset: &str,
    document: &Value,
) -> Result<(), String> {
    rpc.call(
        "studio.project.save",
        json!({
            "session_id": session,
            "name": session,
            "kind": kind,
            "asset": asset,
            "document": document,
        }),
    )?;
    Ok(())
}

fn required_string(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("missing non-empty string field {key}: {value}"))
}

fn merge_object(target: &mut Value, source: &Value, label: &str) -> Result<(), String> {
    let target = target
        .as_object_mut()
        .ok_or_else(|| format!("{label} target is not an object"))?;
    let source = source
        .as_object()
        .ok_or_else(|| format!("{label} source is not an object"))?;
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
    Ok(())
}

fn write_json(path: &Path, value: &Value) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(value)
        .map_err(|error| format!("serialize {}: {error}", path.display()))?;
    text.push('\n');
    fs::write(path, text).map_err(|error| format!("write {}: {error}", path.display()))
}

fn count_files(root: &Path) -> Result<usize, String> {
    let mut count = 0usize;
    for entry in fs::read_dir(root).map_err(|error| format!("read {}: {error}", root.display()))? {
        let entry = entry.map_err(|error| format!("read directory entry: {error}"))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("inspect directory entry: {error}"))?;
        if file_type.is_dir() {
            count += count_files(&entry.path())?;
        } else if file_type.is_file() {
            count += 1;
        }
    }
    Ok(count)
}

fn blueprint(rpc: &mut Rpc, name: &str) -> Result<Blueprint, String> {
    match name {
        "app-a-research" => Ok(app_a()),
        "app-b-team" => Ok(app_b()),
        "app-c-persistent-agent" => app_c(rpc),
        other => Err(format!("no blueprint named {other}")),
    }
}

fn app_a() -> Blueprint {
    let task = "text=INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9;query=ERROR;ignore_case=true";
    let orchestration = single_agent_orchestration(
        "app-a-research-orchestration",
        "app-a-research-agent",
        "researcher-inst",
        "research",
        task,
        128,
        8,
        8,
    );
    Blueprint {
        name: "app-a-research",
        profile_id: "app-a-research-profile",
        model_budget: 8,
        tool_budget: 8,
        agents: vec![
            AgentSpec {
                harness: app_b_durable_harness(
                    "app-a-durable-research-harness",
                    "appad",
                    "local-search",
                ),
                agent_id: "app-a-durable-research-agent",
                instance_name: "durable-researcher-inst",
                profile_component: "appad-model",
                model_adapter: None,
                profile: None,
                tool_pin: Some(("appad-tool", "local-search")),
            },
            AgentSpec {
                harness: app_a_research_harness(),
                agent_id: "app-a-research-agent",
                instance_name: "researcher-inst",
                profile_component: "appa-model",
                model_adapter: None,
                profile: None,
                tool_pin: Some(("appa-tool", "local-search")),
            },
        ],
        additional_harnesses: vec![],
        additional_orchestrations: vec![],
        orchestration,
        run_details: json!({
            "session": {"name": "product-session", "persistent": true},
            "io": {
                "input": {"name": "task", "value_type": "string", "encoding": "text=<bounded lines>;query=<query>;ignore_case=<bool>", "example": task},
                "output": {"name": "result", "value_type": "string", "encoding": "action=final&answer=local-search:json:{count,matches,truncated}"}
            },
            "instructions": {
                "open": "restore the project in a fresh session, bind app-a-research-orchestration, then submit entry_input",
                "followup": "use agent.task.followup with a prior run id for confirmed-context follow-up runs",
                "edit": "edit the Harness draft, then issue new sealed asset versions and refresh orchestration/run digests",
                "save": "save Harness/workflow/agent changes with studio.project.save and registry changes with studio.project.save_runtime",
                "re_admit": "use studio.project.restore with local_tool_declarations in a fresh session before binding",
                "reopen": "for original-Session persistent reopen and new retrieval, select app-a-durable-research-agent (typed Model→Tool→Model assets; no simulator fallback)"
            }
        }),
        readme: readme_a(task),
    }
}

fn app_b() -> Blueprint {
    // The searcher Harness already contributes `text={in};query=ERROR;...`;
    // its task is the raw bounded dataset, not a second copy of those segments.
    let task = "INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9";
    let orchestration = json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "app-b-team",
        "version": VERSION,
        "entry_task": task,
        "agents": [
            {"node": "searcher", "definition": "app-b-searcher-agent", "version": VERSION, "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": "app-b-analyst-agent", "version": VERSION, "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": "app-b-verifier-agent", "version": VERSION, "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": task, "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64},
            {"id": "pipeline", "kind": "sequence", "chain": ["step_a", "step_b", "step_c"]}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 64, "model_calls": 16, "tool_calls": 16}
    });
    Blueprint {
        name: "app-b-team",
        profile_id: "app-b-team-profile",
        model_budget: 12,
        tool_budget: 12,
        agents: vec![
            AgentSpec {
                harness: app_b_searcher_harness(),
                agent_id: "app-b-searcher-agent",
                instance_name: "searcher-inst",
                profile_component: "appb-searcher-model",
                model_adapter: None,
                profile: None,
                tool_pin: Some(("appb-searcher-tool", "local-search")),
            },
            AgentSpec {
                harness: app_b_analyst_harness("/matches"),
                agent_id: "app-b-analyst-agent",
                instance_name: "analyst-inst",
                profile_component: "appb-analyst-model",
                model_adapter: None,
                profile: None,
                tool_pin: Some(("appb-analyst-tool", "local-json")),
            },
            AgentSpec {
                harness: app_b_verifier_harness(),
                agent_id: "app-b-verifier-agent",
                instance_name: "verifier-inst",
                profile_component: "appb-verifier-model",
                model_adapter: None,
                profile: None,
                tool_pin: Some(("appb-verifier-tool", "local-validate")),
            },
            AgentSpec {
                harness: app_b_durable_harness(
                    "app-b-durable-searcher-harness",
                    "appbd-searcher",
                    "local-search",
                ),
                agent_id: "app-b-durable-searcher-agent",
                instance_name: "durable-searcher-inst",
                profile_component: "appbd-searcher-model",
                model_adapter: None,
                profile: Some((
                    "app-b-durable-searcher-profile",
                    "local-search",
                    String::new(),
                )),
                tool_pin: Some(("appbd-searcher-tool", "local-search")),
            },
            AgentSpec {
                harness: app_b_durable_harness(
                    "app-b-durable-analyst-harness",
                    "appbd-analyst",
                    "local-json",
                ),
                agent_id: "app-b-durable-analyst-agent",
                instance_name: "durable-analyst-inst",
                profile_component: "appbd-analyst-model",
                model_adapter: None,
                profile: Some((
                    "app-b-durable-analyst-profile",
                    "local-json",
                    "document={task};path=/matches".to_owned(),
                )),
                tool_pin: Some(("appbd-analyst-tool", "local-json")),
            },
            AgentSpec {
                harness: app_b_durable_harness(
                    "app-b-durable-verifier-harness",
                    "appbd-verifier",
                    "local-validate",
                ),
                agent_id: "app-b-durable-verifier-agent",
                instance_name: "durable-verifier-inst",
                profile_component: "appbd-verifier-model",
                model_adapter: None,
                profile: Some((
                    "app-b-durable-verifier-profile",
                    "local-validate",
                    app_b_verifier_args_template(),
                )),
                tool_pin: Some(("appbd-verifier-tool", "local-validate")),
            },
        ],
        additional_harnesses: vec![],
        additional_orchestrations: vec![app_b_durable_orchestration()],
        orchestration,
        run_details: json!({
            "io": {
                "input": {"name": "task", "value_type": "string", "encoding": "raw bounded lines; the searcher Harness supplies text/query/ignore_case", "example": task},
                "intermediate": {"step_a": "search JSON with matches", "step_b": "analysis JSON projected from /matches"},
                "output": {"name": "step_c.result", "value_type": "string", "encoding": "action=final&answer=local-validate:json:{valid,equal,errors}", "independent_reference": "right={} and expect_equal=false"}
            },
            "instructions": {
                "open": "restore all three agent assets in a fresh session, bind app-b-team, then submit entry_input",
                "parameter_edit_example": "change app-b-analyst-harness prompt path from /matches to /matches/0 and publish new sealed versions",
                "edit": "edit Harness drafts, not sealed agent/Profile/ToolDefinition version 1.0.0 documents",
                "save": "save every changed asset, save_runtime, and refresh orchestration and run configuration digests",
                "re_admit": "restore into a fresh session with local_tool_declarations and bind the edited orchestration before execution"
            }
        }),
        readme: readme_b(task),
    }
}

fn app_c(rpc: &mut Rpc) -> Result<Blueprint, String> {
    let session = "app-c-persistent-agent";
    let scope = "session:app-c-persistent-agent";
    rpc.call(
        "extension.model.register",
        json!({
            "session_id": session,
            "provider_id": "app-c-final-provider",
            "provider_version": VERSION,
            "model_id": "final-task-model",
            "version": VERSION,
            "response_type": "task-final",
            "tool_catalog": ["local-search"],
            "model_budget": 4,
            "tool_budget": 2,
        }),
    )?;
    let snapshot = rpc.call(
        "memory.snapshot.seal",
        json!({
            "session_id": session,
            "asset": "app-c-task-memory",
            "source": "run_input",
            "version": "1",
            "scope": scope,
            "capacity": 4,
            "entries": {"topic": "alpha-first"},
        }),
    )?;
    let identity = snapshot["identity"]["identity_digest"]
        .as_str()
        .ok_or_else(|| "App C snapshot lacks identity_digest".to_owned())?;
    let snapshot_text = required_string(&snapshot, "text")?;
    let task = "obs=task-one-marker";
    let orchestration = single_agent_orchestration(
        "app-c-persistent-orchestration",
        "app-c-task-agent",
        "persistent-task-agent",
        "persistent-task",
        task,
        64,
        4,
        2,
    );
    Ok(Blueprint {
        name: "app-c-persistent-agent",
        profile_id: "app-c-task-profile",
        model_budget: 4,
        tool_budget: 2,
        agents: vec![AgentSpec {
            harness: app_c_task_agent_harness(),
            agent_id: "app-c-task-agent",
            instance_name: "persistent-task-agent",
            profile_component: "appc-model",
            model_adapter: Some("final-task-model"),
            profile: Some(("app-c-task-profile", "local-search", String::new())),
            tool_pin: None,
        }],
        additional_harnesses: vec![app_c_proposal_graph(scope, identity)],
        additional_orchestrations: vec![],
        orchestration,
        run_details: json!({
            "io": {
                "input": {"name": "task", "value_type": "string", "encoding": "obs=<bounded task text> for deterministic finalization", "example": task},
                "output": {"name": "result", "value_type": "string", "encoding": "action=final&answer=<task text>"},
                "followup": "agent.task.followup creates a new run; it never mutates a prior run"
            },
            "session": {"name": "app-c-long-lived", "persistent": true, "instance_name": "persistent-task-agent"},
            "memory_proposal": {
                "harness": "app-c-memory-proposal-harness",
                "workflow": "app-c-memory-proposal-harness",
                "base_asset": "app-c-task-memory",
                "scope": scope,
                "identity_digest": identity,
                "base_snapshot_declaration": {"source": "run_input", "version": "1", "capacity": 4, "entries": {"topic": "alpha-first"}},
                "inputs": {"snap": snapshot_text, "task": "propose topic"},
                "outputs": {"node": "proposal", "contract": "bind with memory.proposal.bind then explicitly accept or reject with memory.proposal.resolve"}
            },
            "instructions": {
                "open": "restore in a fresh session, open app-c-task-agent with persistent=true, then use task submit/advance",
                "reopen": "hibernate only at a committed safe point and reopen the same named persistent session",
                "proposal": "seal the declared base snapshot, prepare the compiled proposal workflow with memory_proposal.inputs, and explicitly resolve its bound proposal",
                "edit": "publish new Harness/agent/Profile versions after edits and refresh the orchestration and run pins",
                "save": "use studio.project.save for authoring assets and studio.project.save_runtime for canonical registry assets",
                "re_admit": "restore with local_tool_declarations before opening a persistent session or preparing a proposal run"
            }
        }),
        readme: readme_c(task, scope),
    })
}

#[allow(clippy::too_many_arguments)]
fn single_agent_orchestration(
    id: &str,
    definition: &str,
    instance_name: &str,
    node: &str,
    task: &str,
    max_turns: u64,
    model_calls: u64,
    tool_calls: u64,
) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": id,
        "version": VERSION,
        "entry_task": task,
        "agents": [{"node": node, "definition": definition, "version": VERSION, "instance_name": instance_name, "capabilities": []}],
        "steps": [{"id": "task-step", "kind": "task", "agent": node, "input": task, "max_turns": max_turns}],
        "edges": [],
        "budget": {"max_delegations": 4, "max_depth": 2, "max_tasks": 4, "max_turns_per_run": max_turns, "model_calls": model_calls, "tool_calls": tool_calls}
    })
}

fn app_a_research_harness() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "app-a-research-harness",
        "version": VERSION,
        "root": "start1",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "limit-stop", "kind": "tool", "component": "appa-limit", "behavior": "fail", "failure": "agentflow.test.semantic@1/StepBudget", "version": VERSION},
            {"id": "m1", "kind": "model", "component": "appa-model", "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "parse1", "kind": "parser", "component": "appa-parser", "behavior": "react_parser", "version": VERSION},
            {"id": "d1", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "toolpath1"},
                {"ordinal": 2, "child": "finish1"},
                {"ordinal": 3, "child": "unknown1"}
            ]},
            {"id": "t1", "kind": "tool", "component": "appa-tool", "behavior": "echo", "version": VERSION, "implementation": "local-search", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "ctx1", "kind": "context", "component": "appa-ctx", "behavior": "join", "prefix": "ctx", "version": VERSION},
            {"id": "unknown1", "kind": "tool", "component": "appa-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/UnknownTool", "version": VERSION},
            {"id": "finish1", "kind": "tool", "component": "appa-finish", "behavior": "echo", "version": VERSION},
            {"id": "m2", "kind": "model", "component": "appa-model", "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "parse2", "kind": "parser", "component": "appa-parser", "behavior": "react_parser", "version": VERSION},
            {"id": "d2", "kind": "decision", "selector": 0, "cases": [
                {"ordinal": 1, "child": "limit-stop"},
                {"ordinal": 2, "child": "finish2"},
                {"ordinal": 3, "child": "unknown2"}
            ]},
            {"id": "unknown2", "kind": "tool", "component": "appa-unknown", "behavior": "fail", "failure": "agentflow.test.semantic@1/BadAction", "version": VERSION},
            {"id": "finish2", "kind": "tool", "component": "appa-finish", "behavior": "echo", "version": VERSION},
            {"id": "start1", "kind": "sequence", "children": ["m1", "parse1", "d1"]},
            {"id": "toolpath1", "kind": "sequence", "children": ["t1", "ctx1", "start2"]},
            {"id": "start2", "kind": "sequence", "children": ["m2", "parse2", "d2"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "context"},
            {"from": "m1", "from_port": "out", "to": "parse1", "to_port": "in"},
            {"from": "parse1", "from_port": "code", "to": "d1", "to_port": "selector"},
            {"from": "m1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "finish1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "ctx1", "to_port": "in"},
            {"from": "m1", "from_port": "out", "to": "ctx1", "to_port": "context"},
            {"from": "task", "from_port": "out", "to": "m2", "to_port": "in"},
            {"from": "ctx1", "from_port": "out", "to": "m2", "to_port": "context"},
            {"from": "m2", "from_port": "out", "to": "parse2", "to_port": "in"},
            {"from": "parse2", "from_port": "code", "to": "d2", "to_port": "selector"},
            {"from": "m2", "from_port": "out", "to": "finish2", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "unknown2", "to_port": "in"},
            {"from": "m2", "from_port": "out", "to": "limit-stop", "to_port": "in"}
        ],
        "budgets": {"model_calls": 4, "tool_calls": 8, "invocations": 24, "advance_turns": 128}
    })
}

fn app_b_searcher_harness() -> Value {
    simple_tool_harness(
        "app-b-searcher-harness",
        "appb-searcher-prompt",
        "text={in};query=ERROR;ignore_case=true",
        "appb-searcher-tool",
        "local-search",
        "appb-searcher-model",
    )
}

fn app_b_analyst_harness(path: &str) -> Value {
    simple_tool_harness(
        "app-b-analyst-harness",
        "appb-analyst-prompt",
        &format!("document={{in}};path={path}"),
        "appb-analyst-tool",
        "local-json",
        "appb-analyst-model",
    )
}

fn simple_tool_harness(
    id: &str,
    prompt_component: &str,
    prefix: &str,
    tool_component: &str,
    implementation: &str,
    model_component: &str,
) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": VERSION,
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "p1", "kind": "prompt", "component": prompt_component, "behavior": "prompt", "prefix": prefix, "version": VERSION},
            {"id": "t1", "kind": "tool", "component": tool_component, "behavior": "echo", "version": VERSION, "implementation": implementation, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m1", "kind": "model", "component": model_component, "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["p1", "t1", "m1"]}
        ],
        "edges": [
            {"from": "task", "from_port": "out", "to": "p1", "to_port": "in"},
            {"from": "p1", "from_port": "out", "to": "t1", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "m1", "to_port": "in"},
            {"from": "t1", "from_port": "out", "to": "m1", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 2, "invocations": 6, "advance_turns": 64}
    })
}

/// The verifier prompt prefix for the normal App B verifier harness: B's
/// actual analysis (`{in}`) is validated against independent required rules
/// with an empty independent reference (`right={}`, `expect_equal=false`).
fn app_b_verifier_prefix() -> String {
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
        "left={{in}};right=json:%7B%7D;parse_json=true;required=json:{required};expect_equal=false"
    )
}

/// The verifier Profile `args_template` shared design with the normal App B
/// verifier prompt: B's actual analysis (bound as `{task}`) is validated
/// against independent required rules with an empty independent reference
/// (`right={}`, `expect_equal=false`).
fn app_b_verifier_args_template() -> String {
    app_b_verifier_prefix().replace("{in}", "{task}")
}

fn app_b_verifier_harness() -> Value {
    simple_tool_harness(
        "app-b-verifier-harness",
        "appb-verifier-prompt",
        &app_b_verifier_prefix(),
        "appb-verifier-tool",
        "local-validate",
        "appb-verifier-model",
    )
}

/// Durable App B harness: tool-first (`task → m1 → t1 → m2`) because the R32
/// durable authority refuses unsealed simulator nodes, so no prompt reshaping
/// runs inside a durable child run. The real upstream-result reshaping happens
/// in the sealed agent Profile instead: the `args_template` model config binds
/// the actual consumed task into the bound tool's segment arguments.
fn app_b_durable_harness(id: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": id,
        "version": VERSION,
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "t1", "kind": "tool", "component": format!("{component}-tool"), "behavior": "echo", "version": VERSION, "implementation": adapter, "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "m2", "kind": "model", "component": format!("{component}-model"), "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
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

fn app_b_durable_orchestration() -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": "app-b-durable-team",
        "version": VERSION,
        "entry_task": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true",
        "agents": [
            {"node": "searcher", "definition": "app-b-durable-searcher-agent", "version": VERSION, "instance_name": "durable-searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": "app-b-durable-analyst-agent", "version": VERSION, "instance_name": "durable-analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": "app-b-durable-verifier-agent", "version": VERSION, "instance_name": "durable-verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": "text=ERROR disk full on node7\nERROR timeout on node9;query=ERROR;ignore_case=true", "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64},
            {"id": "pipeline", "kind": "sequence", "chain": ["step_a", "step_b", "step_c"]}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task", "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {"max_delegations": 8, "max_depth": 4, "max_tasks": 8, "max_turns_per_run": 64, "model_calls": 16, "tool_calls": 16}
    })
}

fn app_c_task_agent_harness() -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "app-c-task-agent-harness",
        "version": VERSION,
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "appc-model", "behavior": "react_model", "version": VERSION, "implementation": "react-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}],
        "budgets": {"model_calls": 2, "tool_calls": 0, "invocations": 2, "advance_turns": 64}
    })
}

fn app_c_proposal_graph(scope: &str, identity: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": "app-c-memory-proposal-harness",
        "version": VERSION,
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "snap", "kind": "input", "name": "snap", "value_type": "string"},
            {"id": "read", "kind": "context", "component": "appc-read", "behavior": "memory_read", "prefix": format!("key=topic;scope={scope};identity={identity}"), "version": VERSION},
            {"id": "model", "kind": "model", "component": "appc-prop-model", "behavior": "prefix", "prefix": "decision", "version": VERSION},
            {"id": "proposal", "kind": "context", "component": "appc-propose", "behavior": "memory_propose", "prefix": format!("key=topic;scope={scope};identity={identity};next_version=2"), "version": VERSION},
            {"id": "main", "kind": "sequence", "children": ["read", "model", "proposal"]}
        ],
        "edges": [
            {"from": "snap", "from_port": "out", "to": "read", "to_port": "in"},
            {"from": "read", "from_port": "out", "to": "model", "to_port": "in"},
            {"from": "task", "from_port": "out", "to": "proposal", "to_port": "in"},
            {"from": "snap", "from_port": "out", "to": "proposal", "to_port": "context"}
        ],
        "budgets": {"model_calls": 2, "tool_calls": 8, "invocations": 8, "advance_turns": 64}
    })
}

fn common_readme(title: &str, project: &str) -> String {
    format!(
        "# {title}\n\nCanonical Round36 application assets, version 1.0.0. The generator assembled and re-admitted these assets but did not execute a run.\n\n## Open and re-admit\n\n1. Copy the `{project}` directory into the Studio bridge's chosen projects parent, or import `{project}.project.json` with `studio.project.import`.\n2. In a fresh session, bootstrap the registry and declare the three local implementations exactly as listed in `run-configs/{project}-run.runconfig.json` under `local_tool_declarations`.\n3. Call `studio.project.restore` for `{project}` with those declarations. Bind the saved orchestration before submitting work. No frontend-only reconstruction is needed.\n\n## Edit, version, and save\n\nHarness JSON files are editable drafts. Agent assets, Profiles, and ToolDefinitions at version 1.0.0 are sealed: after an edit, publish new IDs or a new version rather than overwriting them. Reassemble and register changed agents, instantiate and seal their Profiles, save each authoring asset with `studio.project.save`, then call `studio.project.save_runtime`. Refresh the orchestration and run-configuration digests and re-admit into another fresh session before use.\n"
    )
}

fn readme_a(task: &str) -> String {
    let mut text = common_readme("App A: research organizer", "app-a-research");
    write!(
        text,
        "\n## Use\n\nBind `orchestrations/app-a-research-orchestration.orchestration.json`. Input is one bounded string `text=<lines>;query=<query>;ignore_case=<bool>`; the included example is:\n\n```text\n{task}\n```\n\nSubmit it through the restored research agent or its one-step orchestration. The result is a final-action string containing `local-search:json:` followed by `count`, `matches`, and `truncated`. Use `agent.task.followup` with a prior run ID for a new confirmed-context follow-up; do not resume a terminal run.\n"
    )
    .expect("write App A README");
    text
}

fn readme_b(task: &str) -> String {
    let mut text = common_readme("App B: three-agent data team", "app-b-team");
    write!(
        text,
        "\n## Use\n\nBind `orchestrations/app-b-team.orchestration.json` and supply the entry task:\n\n```text\n{task}\n```\n\nThe searcher emits match JSON, the analyst projects `/matches` into `count/items/truncated`, and the verifier emits validation JSON. Verification uses independent required rules with `right={{}}` and `expect_equal=false`; `equal=false` is expected and is not self-comparison. To change analysis, edit the analyst Harness prompt path (for example `/matches/0`), publish new sealed versions, update the orchestration/run pins, save, and re-admit.\n\n## Durable collaboration\n\n`orchestrations/app-b-durable-team.orchestration.json` runs the same three durable agents as one real data chain: step B consumes A's actual search result through the `step_a.result → step_b.task` data edge, and step C consumes B's actual analysis through `step_b.result → step_c.task` plus its own independent validation rules. Two different entry tasks produce two different chain results, and a mid-flight hibernate plus restore keeps the completed results and their provenance without repeating finished calls.\n"
    )
    .expect("write App B README");
    text
}

fn readme_c(task: &str, scope: &str) -> String {
    let mut text = common_readme("App C: persistent task agent", "app-c-persistent-agent");
    write!(
        text,
        "\n## Persistent task use\n\nAfter restore, open `app-c-task-agent` with instance name `persistent-task-agent`, session name `app-c-long-lived`, and `persistent=true`. Submit bounded text such as `{task}`; the result is a final-action answer. Use Followup for new input after a run, hibernate only at a committed safe point, and reopen the same named session.\n\n## Explicit memory proposal\n\nThe proposal Harness and compiled workflow are `app-c-memory-proposal-harness`. Seal the base snapshot declared in the run configuration with scope `{scope}`, then prepare the compiled proposal workflow using `memory_proposal.inputs.snap` and `.task`. Bind node `proposal` with `memory.proposal.bind`; explicitly accept or reject with `memory.proposal.resolve`. A rejected proposal creates no effective snapshot, and accepting does not rewrite prior runs.\n"
    )
    .expect("write App C README");
    text
}
