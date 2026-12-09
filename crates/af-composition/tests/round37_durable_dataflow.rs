//! Round37 durable App B real data-flow closure targeted acceptance (goal §三, §十二 B/I):
//! - The durable App B orchestration passes A's ACTUAL retrieval result to
//!   Agent B and B's ACTUAL analysis to Agent C through real `result → task`
//!   data edges. No step input is a preset document impersonating an upstream
//!   output: B's items carry A's match provenance and C validates B's actual
//!   analysis against independent required rules.
//! - Two distinct user inputs produce two distinct correct chain results.
//! - Mid-flight hibernate + real OS-process exit + restore of the SAME
//!   collaboration keeps the completed results and their provenance with zero
//!   repeated business calls, and full replay plus checkpoint+tail stay
//!   consistent with zero replay handler calls.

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
            "request_id": format!("r37-{}-{}", self.child.id(), self.seq),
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
        let registered = host.ok(
            "studio.tool.local.register",
            json!({
                "session_id": session,
                "adapter_id": id,
                "version": "1.0.0",
                "operation": op,
                "result_cap": 64
            }),
        );
        assert_eq!(registered["external_service"], false);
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

/// Durable App B harness: tool-first (`task → m1 → t1 → m2`) because the R32
/// durable authority refuses unsealed simulator nodes, so no prompt reshaping
/// runs inside a durable child run. The real upstream-result reshaping happens
/// in the sealed agent Profile via the `args_template` model config.
fn r37_durable_harness(unique: u32, name: &str, component: &str, adapter: &str) -> Value {
    json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r37-appbd-{name}-{unique}"),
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

fn r37_verifier_args_template() -> String {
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

fn register_r37_durable_team(
    host: &mut Host,
    session: &str,
    unique: u32,
) -> (String, String, String) {
    bootstrap_app_assets(host, session);
    let inst_a = register_user_agent(
        host,
        session,
        &r37_durable_harness(unique, "searcher", "appbd-searcher", "local-search"),
        &format!("r37bd-searcher-{unique}"),
        "searcher-inst",
    );
    let inst_b = register_user_agent(
        host,
        session,
        &r37_durable_harness(unique, "analyst", "appbd-analyst", "local-json"),
        &format!("r37bd-analyst-{unique}"),
        "analyst-inst",
    );
    let inst_c = register_user_agent(
        host,
        session,
        &r37_durable_harness(unique, "verifier", "appbd-verifier", "local-validate"),
        &format!("r37bd-verifier-{unique}"),
        "verifier-inst",
    );
    for (profile_id, instance, component, tool, args_template) in [
        (
            format!("r37bd-prof-searcher-{unique}"),
            &inst_a,
            "appbd-searcher-model",
            "local-search",
            "text={task};query=ERROR;ignore_case=true".to_owned(),
        ),
        (
            format!("r37bd-prof-analyst-{unique}"),
            &inst_b,
            "appbd-analyst-model",
            "local-json",
            "document={task};path=/matches".to_owned(),
        ),
        (
            format!("r37bd-prof-verifier-{unique}"),
            &inst_c,
            "appbd-verifier-model",
            "local-validate",
            r37_verifier_args_template(),
        ),
    ] {
        let mut config = json!({"default_tool": tool, "final_on_observation": "true"});
        if !args_template.is_empty() {
            config["args_template"] = json!(args_template);
        }
        let profile = json!({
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
        });
        host.ok(
            "studio.profile.register",
            json!({"session_id": session, "profile": profile}),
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
    (inst_a, inst_b, inst_c)
}

/// The durable orchestration document with REAL data edges: B consumes A's
/// result, C consumes B's result. No preset downstream input.
fn r37_durable_doc(tag: &str, unique: u32, entry: &str) -> Value {
    json!({
        "format": "agentflow.orchestration.experimental",
        "format_version": 1,
        "id": format!("r37-appbd-seq-{tag}-{unique}"),
        "version": "1.0.0",
        "entry_task": entry,
        "agents": [
            {"node": "searcher", "definition": format!("r37bd-searcher-{unique}"), "version": "1.0.0", "instance_name": "searcher-inst", "capabilities": []},
            {"node": "analyst", "definition": format!("r37bd-analyst-{unique}"), "version": "1.0.0", "instance_name": "analyst-inst", "capabilities": []},
            {"node": "verifier", "definition": format!("r37bd-verifier-{unique}"), "version": "1.0.0", "instance_name": "verifier-inst", "capabilities": []}
        ],
        "steps": [
            {"id": "step_a", "kind": "task", "agent": "searcher", "input": entry, "max_turns": 64},
            {"id": "step_b", "kind": "task", "agent": "analyst", "input": {"from": "step_a", "port": "result"}, "max_turns": 64},
            {"id": "step_c", "kind": "task", "agent": "verifier", "input": {"from": "step_b", "port": "result"}, "max_turns": 64}
        ],
        "edges": [
            {"from_step": "step_a", "from_port": "result", "to_step": "step_b", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"},
            {"from_step": "step_b", "from_port": "result", "to_step": "step_c", "to_port": "task",
             "output_type": "string", "input_type": "string", "budget_owner": "root", "on_failure": "abort"}
        ],
        "budget": {
            "max_delegations": 8,
            "max_depth": 4,
            "max_tasks": 8,
            "max_turns_per_run": 64,
            "model_calls": 16,
            "tool_calls": 16
        }
    })
}

/// Strips the final-action envelope from a stored step result.
fn final_answer_envelope(result: &str) -> &str {
    result
        .strip_prefix("action=final&answer=")
        .unwrap_or(result)
}

/// Parses the JSON payload out of a tool-fact transport envelope.
fn fact_json(answer: &str) -> Value {
    let start = answer.find("json:").expect("json: payload marker") + "json:".len();
    let payload = answer[start..].trim_start();
    let offset = payload.find('{').expect("json object opening brace");
    let payload = &payload[offset..];
    let mut depth = 0usize;
    let mut end = 0usize;
    for (index, ch) in payload.char_indices() {
        match ch {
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
    assert!(
        end > 0,
        "no balanced JSON object after json: marker: {answer}"
    );
    serde_json::from_str(&payload[..end])
        .unwrap_or_else(|error| panic!("parse tool fact payload {error}: {payload}"))
}

/// Bounded user text: deliberately free of `;`, `=`, `|`, `&` and `obs=`.
fn bounded_text(text: &str) -> &str {
    assert!(!text.contains(';') && !text.contains('=') && !text.contains('|'));
    assert!(!text.contains('&') && !text.contains("obs="));
    text
}

fn receipt_adapter_ids(run_root: &std::path::Path, run_id: &str) -> Vec<String> {
    let view = DurableRunStore::open_view_from_store(run_root, run_id).expect("open child run");
    let state = verify_r32_facts(run_id, view.facts()).expect("verify r32 facts");
    let mut ids: Vec<String> = state
        .effects
        .iter()
        .filter(|effect| effect.phase == "receipt")
        .filter(|effect| !effect.adapter_id.is_empty())
        .map(|effect| effect.adapter_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn receipt_digest_chain(run_root: &std::path::Path, run_id: &str) -> String {
    let view = DurableRunStore::open_view_from_store(run_root, run_id).expect("open child run");
    let state = verify_r32_facts(run_id, view.facts()).expect("verify r32 facts");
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
}

fn supervise_real_exit_and_mint_receipts(
    host_a: &mut Host,
    outer: &str,
    project: &str,
    collab_id: &str,
) {
    host_a.shutdown();
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let exited = authority
        .reap_child(&mut host_a.child)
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

fn verify_full_replay_and_checkpoint_tail_zero_calls(run_ids: &[String]) {
    let authority =
        R32HostAuthority::open_formal_host_root(&formal_host_root_path().unwrap()).unwrap();
    let run_root = formal_host_run_root_path().unwrap();
    let world = af_composition::CompileWorld::load().expect("compile world");
    for run_id in run_ids {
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
            "full replay must verify committed turns for child run {run_id}"
        );
        assert!(
            !replay.checkpoints_checked.is_empty(),
            "checkpoint+tail must be checked for child run {run_id}"
        );
        assert_eq!(
            replay.handler_calls, 0,
            "replay must invoke zero business handler calls for {run_id}"
        );
        assert_eq!(replay.provider_calls, 0);
        assert_eq!(replay.mcp_calls, 0);
    }
}

/// Asserts the completed chain facts for one instance: A's real search fact,
/// B's analysis deriving from A's actual matches, and C's independent
/// validation of B's actual analysis.
fn assert_chain_provenance(tag: &str, inst: &Value, expected_count: u64, expected_text: &str) {
    assert_eq!(inst["phase"], "succeeded", "{tag}: {inst}");
    let history = inst["history"].as_array().unwrap();
    assert_eq!(history.len(), 3, "{tag}: exact three child runs: {inst}");
    for row in history {
        assert_eq!(row["terminal"], "succeeded", "{tag}: {row}");
    }
    let result_a = inst["results"]["step_a"].as_str().unwrap();
    let result_b = inst["results"]["step_b"].as_str().unwrap();
    let result_c = inst["results"]["step_c"].as_str().unwrap();

    let fact_a = fact_json(final_answer_envelope(result_a));
    assert_eq!(fact_a["count"], expected_count, "{tag}: {fact_a}");
    let texts: Vec<&str> = fact_a["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["text"].as_str().unwrap())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains(expected_text)),
        "{tag}: expected match text missing: {texts:?}"
    );

    // B consumed A's actual result: same count and same match provenance.
    let fact_b = fact_json(final_answer_envelope(result_b));
    assert_eq!(fact_b["count"], expected_count, "{tag}: {fact_b}");
    assert_eq!(
        fact_b["items"].as_array().unwrap().len() as u64,
        expected_count,
        "{tag}: {fact_b}"
    );
    assert_eq!(
        fact_b["items"][0]["text"], fact_a["matches"][0]["text"],
        "{tag}: B's analysis must derive from A's actual result, not a preset"
    );

    // C consumed B's actual analysis and validated it with independent rules.
    let fact_c = fact_json(final_answer_envelope(result_c));
    assert_eq!(fact_c["valid"], true, "{tag}: {fact_c}");
    assert_eq!(
        fact_c["equal"], false,
        "{tag}: independent reference, not self-equality: {fact_c}"
    );
}

#[allow(clippy::needless_pass_by_value)]
fn advance_once(host: &mut Host, outer: &str, collab_id: &str, extra: Value) -> Value {
    let mut params = json!({"session_id": outer, "instance_id": collab_id, "max_actions": 1});
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            params[k] = v.clone();
        }
    }
    host.ok("agent.orchestration.durable.advance", params)
}

/// Drives one fresh durable chain to `succeeded` and returns the instance.
fn run_chain_to_success(
    host: &mut Host,
    outer: &str,
    collab_id: &str,
    entry: &str,
    unique: u32,
) -> Value {
    host.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-{collab_id}"),
            "document": r37_durable_doc("chain", unique, entry),
        }),
    );
    host.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    let mut last = Value::Null;
    for _ in 0..64 {
        last = advance_once(host, outer, collab_id, json!({}));
        let phase = last["instance"]["phase"].as_str().unwrap_or("");
        assert_ne!(
            phase,
            "failed",
            "durable chain {collab_id} failed: history={} terminal_error={} results={}",
            last["instance"]["history"],
            last["instance"]["terminal_error"],
            last["instance"]["results"]
        );
        if phase == "succeeded" {
            return last["instance"].clone();
        }
    }
    panic!("durable chain {collab_id} did not reach succeeded: {last}");
}

#[test]
fn durable_chain_consumes_upstream_results_two_inputs_and_provenance() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(700);
    let outer = format!("r37-appbd-chain-{unique}");
    let mut host = Host::spawn();
    let (_a, _b, _c) = register_r37_durable_team(&mut host, &outer, unique);

    let entry_one =
        bounded_text("INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9");
    let entry_two = bounded_text("ERROR alpha one\nERROR beta two\nERROR gamma three");

    let inst_one = run_chain_to_success(
        &mut host,
        &outer,
        &format!("r37-collab-one-{unique}"),
        entry_one,
        unique,
    );
    assert_chain_provenance("input-one", &inst_one, 2, "disk full on node7");

    let inst_two = run_chain_to_success(
        &mut host,
        &outer,
        &format!("r37-collab-two-{unique}"),
        entry_two,
        unique,
    );
    assert_chain_provenance("input-two", &inst_two, 3, "alpha one");

    // Distinct inputs produce distinct corresponding chain results.
    let search_one = inst_one["results"]["step_a"].as_str().unwrap();
    let search_two = inst_two["results"]["step_a"].as_str().unwrap();
    assert_ne!(
        search_one, search_two,
        "distinct entries must search differently"
    );
    let analysis_one = inst_one["results"]["step_b"].as_str().unwrap();
    let analysis_two = inst_two["results"]["step_b"].as_str().unwrap();
    assert_ne!(
        analysis_one, analysis_two,
        "analyses must derive from their own input"
    );
    // The verifier output is a structural validation fact; both chains must
    // validate, while the validated DATA already differed upstream.
    let fact_c_one = fact_json(final_answer_envelope(
        inst_one["results"]["step_c"].as_str().unwrap(),
    ));
    let fact_c_two = fact_json(final_answer_envelope(
        inst_two["results"]["step_c"].as_str().unwrap(),
    ));
    assert_eq!(fact_c_one["valid"], json!(true));
    assert_eq!(fact_c_two["valid"], json!(true));

    // The consumed upstream input is the ACTUAL prior result, not a preset:
    // B's run input equals A's stored result text for both instances.
    for (inst, tag) in [(&inst_one, "one"), (&inst_two, "two")] {
        let result_a = inst["results"]["step_a"].as_str().unwrap();
        let result_b = inst["results"]["step_b"].as_str().unwrap();
        assert!(
            result_b.contains("local-json:json:"),
            "{tag}: B must finalize from its own local-json observation: {result_b}"
        );
        let fact_b = fact_json(final_answer_envelope(result_b));
        let fact_a = fact_json(final_answer_envelope(result_a));
        assert_eq!(
            fact_b["items"][0]["text"], fact_a["matches"][0]["text"],
            "{tag}: B's first item text must equal A's first match text"
        );
    }
    host.shutdown();
}

#[test]
fn durable_chain_midflight_restore_preserves_provenance_zero_duplicates() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id().wrapping_add(800);
    let outer = format!("r37-appbd-rec-{unique}");
    let collab_id = format!("r37-collab-rec-{unique}");
    let entry =
        bounded_text("INFO boot ok\nERROR disk full on node7\nINFO retry\nERROR timeout on node9");

    // === Process A: real durable chain up to a mid-flight safe point ===
    let mut host_a = Host::spawn();
    let (_a, _b, _c) = register_r37_durable_team(&mut host_a, &outer, unique);
    host_a.ok(
        "agent.orchestration.durable.prepare",
        json!({
            "session_id": outer,
            "instance_id": collab_id,
            "execution_id": format!("exec-{collab_id}"),
            "document": r37_durable_doc("rec", unique, entry),
        }),
    );
    host_a.ok(
        "agent.orchestration.durable.start",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    advance_once(&mut host_a, &outer, &collab_id, json!({}));
    let after_a = advance_once(&mut host_a, &outer, &collab_id, json!({}));
    assert_eq!(after_a["instance"]["history"][0]["task_id"], "step_a");
    assert_eq!(after_a["instance"]["history"][0]["terminal"], "succeeded");
    let run_a = after_a["instance"]["history"][0]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let result_a = after_a["instance"]["results"]["step_a"]
        .as_str()
        .unwrap()
        .to_owned();
    advance_once(&mut host_a, &outer, &collab_id, json!({}));
    let mid_b = advance_once(
        &mut host_a,
        &outer,
        &collab_id,
        json!({"child_max_turns": 4}),
    );
    assert!(
        mid_b["instance"]["history"][1]["terminal"].is_null(),
        "Agent B must remain nonterminal at the safe handoff point: {mid_b}"
    );
    let run_b = mid_b["instance"]["history"][1]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // Safe-point hibernate with real process exit and receipts.
    let hib = loop {
        match host_a.call(
            "agent.orchestration.durable.hibernate",
            json!({"session_id": outer, "instance_id": collab_id}),
        ) {
            Ok(value) => break value,
            Err(error) if error.contains("unsafe_pause_point") => {
                let step = advance_once(
                    &mut host_a,
                    &outer,
                    &collab_id,
                    json!({"child_max_turns": 2}),
                );
                assert!(
                    step["instance"]["history"][1]["terminal"].is_null(),
                    "Agent B completed before the mid-flight handoff",
                );
            }
            Err(error) => panic!("hibernate failed: {error}"),
        }
    };
    assert_eq!(hib["hibernated"], true);
    assert_eq!(hib["cancelled"], false);
    assert_eq!(hib["released_nonterminal_runs"], json!([run_b]));
    supervise_real_exit_and_mint_receipts(
        &mut host_a,
        &outer,
        "studio-default-project",
        &collab_id,
    );
    let run_root = formal_host_run_root_path().unwrap();
    let receipts_a_before = receipt_digest_chain(&run_root, &run_a);

    // === Process B (fresh OS process): restore the SAME collaboration ===
    let mut host_b = Host::spawn();
    register_r37_durable_team(&mut host_b, &outer, unique);
    let restored = host_b.ok(
        "agent.orchestration.durable.restore",
        json!({"session_id": outer, "instance_id": collab_id}),
    );
    assert_eq!(restored["restore"]["restored"], true);
    assert_eq!(restored["restore"]["owner_generation"], 2);
    assert_eq!(restored["restore"]["recovery_blocked"], false);
    assert_eq!(
        restored["restore"]["terminal_children_restored_read_only"],
        json!([run_a])
    );
    assert_eq!(
        restored["restore"]["nonterminal_children_taken_over"],
        json!([run_b])
    );
    let mut final_inst = restored["instance"].clone();
    for _iteration in 0..24 {
        if final_inst["phase"] == "succeeded" {
            break;
        }
        let step = host_b.ok(
            "agent.orchestration.durable.advance",
            json!({"session_id": outer, "instance_id": collab_id, "max_actions": 4}),
        );
        final_inst = step["instance"].clone();
    }
    assert_eq!(final_inst["phase"], "succeeded", "{final_inst}");
    let history = final_inst["history"].as_array().unwrap();
    assert_eq!(history.len(), 3, "exact three child runs, zero duplicates");
    assert_eq!(history[0]["run_id"], json!(run_a));
    assert_eq!(history[1]["run_id"], json!(run_b));
    assert_eq!(history[2]["task_id"], "step_c");
    assert_eq!(history[2]["terminal"], "succeeded");

    // Results and provenance survive the restore: B still derives from A's
    // actual result, C validates B's actual analysis.
    assert_eq!(
        final_inst["results"]["step_a"].as_str().unwrap(),
        result_a,
        "restored A result must stay identical"
    );
    let fact_a = fact_json(final_answer_envelope(result_a.as_str()));
    let result_b_restored = final_inst["results"]["step_b"].as_str().unwrap();
    let fact_b = fact_json(final_answer_envelope(result_b_restored));
    assert_eq!(
        fact_b["items"][0]["text"], fact_a["matches"][0]["text"],
        "restored B analysis must still derive from A's actual result"
    );
    let result_c = final_inst["results"]["step_c"].as_str().unwrap();
    let fact_c = fact_json(final_answer_envelope(result_c));
    assert_eq!(fact_c["valid"], true, "{fact_c}");
    assert_eq!(fact_c["equal"], false, "{fact_c}");

    // Completed Agent A business: zero repeated calls across the handoff.
    let receipts_a_after = receipt_digest_chain(&run_root, &run_a);
    assert_eq!(
        receipts_a_after, receipts_a_before,
        "Agent A completed work must have zero repeated business calls"
    );

    // Real adapter identities in the durable receipts of each child run.
    let run_c = history[2]["run_id"].as_str().unwrap().to_owned();
    let ids_a = receipt_adapter_ids(&run_root, &run_a);
    let ids_b = receipt_adapter_ids(&run_root, &run_b);
    let ids_c = receipt_adapter_ids(&run_root, &run_c);
    assert!(ids_a.iter().any(|id| id == "local-search"), "{ids_a:?}");
    assert!(ids_b.iter().any(|id| id == "local-json"), "{ids_b:?}");
    assert!(ids_c.iter().any(|id| id == "local-validate"), "{ids_c:?}");

    // Full replay and checkpoint+tail with zero business calls.
    verify_full_replay_and_checkpoint_tail_zero_calls(&[run_a, run_b, run_c]);
    host_b.shutdown();
}
