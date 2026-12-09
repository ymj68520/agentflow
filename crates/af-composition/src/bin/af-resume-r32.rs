//! Round32 real sequential OS-process handoff fixture. Deterministic local
//! adapters only; no Provider/MCP/network/credential access.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use af_composition::durable_replay::replay_store_read_only;
use af_composition::durable_takeover::{R32ExecutionGrant, R32HostAuthority};
use af_composition::{
    AdapterBindingRequest, AdapterHandler, AdapterIdentity, AdapterRegistry, CompileWorld,
    EchoToolAdapter, ModelAction, ModelAdapter, ModelRequest, ModelResponse, PolicyModelAdapter,
    PolicyRule, RunRepository, ToolAdapter, ToolRequest, ToolResult, WorkflowDocument,
};
use serde_json::{Value, json};

#[derive(Debug, Default)]
struct CallCounters {
    model: Arc<AtomicUsize>,
    tool: Arc<AtomicUsize>,
}

struct CountingModel {
    inner: PolicyModelAdapter,
    calls: Arc<AtomicUsize>,
}

impl ModelAdapter for CountingModel {
    fn identity(&self) -> &AdapterIdentity {
        self.inner.identity()
    }

    fn invoke(&self, request: &ModelRequest) -> ModelResponse {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.invoke(request)
    }
}

struct CountingTool {
    inner: EchoToolAdapter,
    calls: Arc<AtomicUsize>,
}

impl ToolAdapter for CountingTool {
    fn identity(&self) -> &AdapterIdentity {
        self.inner.identity()
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.invoke(request)
    }
}

fn handler(counters: &CallCounters) -> AdapterHandler {
    let model = PolicyModelAdapter::new(
        "model-r32",
        "v1",
        vec![PolicyRule {
            keyword: "r32".to_owned(),
            action: ModelAction::Final {
                answer: "model-r32-final".to_owned(),
            },
        }],
        "source-r32",
    )
    .expect("policy model");
    let mut registry = AdapterRegistry::new();
    registry
        .register_model(Arc::new(CountingModel {
            inner: model,
            calls: Arc::clone(&counters.model),
        }))
        .expect("register model");
    registry
        .register_tool(Arc::new(CountingTool {
            inner: EchoToolAdapter::new("source-r32", "v1", "source").expect("echo tool"),
            calls: Arc::clone(&counters.tool),
        }))
        .expect("register tool");
    let snapshot = registry
        .bind(&[
            AdapterBindingRequest {
                component: "final-agent",
                adapter_id: "model-r32",
                role: "agent",
            },
            AdapterBindingRequest {
                component: "first-tool",
                adapter_id: "source-r32",
                role: "tool",
            },
            AdapterBindingRequest {
                component: "second-tool",
                adapter_id: "source-r32",
                role: "tool",
            },
        ])
        .expect("bind adapters");
    AdapterHandler::new(&registry, snapshot).expect("typed handler")
}

fn workflow() -> WorkflowDocument {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/round32-resume.workflow.json");
    WorkflowDocument::parse(&std::fs::read_to_string(path).expect("workflow bytes"))
        .expect("workflow parse")
}

fn inputs() -> BTreeMap<String, String> {
    BTreeMap::from([("topic".to_owned(), "r32-cross-process".to_owned())])
}

fn argument(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn required(args: &[String], name: &str) -> Result<String, String> {
    argument(args, name).ok_or_else(|| format!("missing required {name}"))
}

fn effect_count(repo: &RunRepository, run_id: &str, kind: &str) -> usize {
    repo.durable_facts(run_id)
        .expect("durable facts")
        .iter()
        .filter(|fact| fact.fact_kind == kind)
        .count()
}

fn process_a(
    approved: &Path,
    run_root: &Path,
    run_id: &str,
    fault: Option<&str>,
) -> Result<Value, String> {
    let authority = R32HostAuthority::open(approved).map_err(|error| error.to_string())?;
    let counters = CallCounters::default();
    let mut repo = RunRepository::new(CompileWorld::load().map_err(|error| error.to_string())?);
    repo.set_historical_access_context("sess-r32-a", "proj-r32-a");
    repo.enable_durable_store(run_root);
    repo.prepare_run(&workflow(), &inputs(), Some(run_id))
        .map_err(|error| error.to_string())?;
    let owner_id = authority.new_owner_id("process-a");
    let access = repo.historical_access_context().clone();
    let grant = authority
        .issue_grant(run_root, run_id, &access, "execute_initial", &owner_id)
        .map_err(|error| error.to_string())?;
    repo.start_driver_with_handler_r32(run_id, handler(&counters), &authority, &grant)
        .map_err(|error| error.to_string())?;
    if let Some(phase) = fault {
        if phase == "post_disk" {
            repo.arm_post_disk_publish_fault("r32-disk-ahead-fixture");
        } else {
            repo.arm_r32_effect_fault(phase)
                .map_err(|error| error.to_string())?;
        }
    }
    let mut first_receipt_turn = None;
    for _ in 0..64 {
        match repo.advance_run(run_id, 1) {
            Ok(view) => {
                if fault.is_none() && effect_count(&repo, run_id, "r32.effect_receipt") == 1 {
                    first_receipt_turn =
                        Some(repo.durable_status(run_id).expect("status").mirrored_turns);
                    assert!(view.terminal.is_none(), "fixture must stop before terminal");
                    break;
                }
            }
            Err(error) => {
                let expected = match fault {
                    Some("after_dispatch") => "r32_injected_after_dispatch",
                    Some("after_receipt") => "r32_injected_after_receipt",
                    Some("post_disk") => "disk_committed_memory_publish_failed",
                    _ => "",
                };
                if error.code() != expected {
                    return Err(format!("unexpected advance error: {error}"));
                }
                first_receipt_turn =
                    Some(repo.durable_status(run_id).expect("status").mirrored_turns);
                break;
            }
        }
    }
    let first_receipt_turn = first_receipt_turn.ok_or("no first Effect boundary produced")?;
    let before = repo
        .r32_recovery_view(run_id)
        .map_err(|error| error.to_string())?;
    if fault == Some("post_disk") {
        let blocked = repo
            .commit_blocked_status(run_id)
            .map_err(|error| error.to_string())?
            .ok_or("post-disk run must be CommitBlocked")?;
        if !blocked.disk_ahead_of_memory {
            return Err("post-disk fixture did not leave disk ahead of memory".to_owned());
        }
    }
    let close = repo
        .close_execution_owner(run_id)
        .map_err(|error| error.to_string())?;
    let expected_tools = usize::from(!matches!(fault, Some("after_dispatch" | "post_disk")));
    if counters.model.load(Ordering::SeqCst) != 0
        || counters.tool.load(Ordering::SeqCst) != expected_tools
    {
        return Err(format!(
            "process A call counts differ from fault {fault:?}: model={} tool={}",
            counters.model.load(Ordering::SeqCst),
            counters.tool.load(Ordering::SeqCst)
        ));
    }
    Ok(json!({
        "ok": true,
        "mode": "process-a",
        "pid": std::process::id(),
        "run_id": run_id,
        "fault": fault,
        "disk_ahead_of_memory": fault == Some("post_disk"),
        "first_receipt_turn": first_receipt_turn,
        "turns_before_handoff": repo.r32_recovery_view(run_id).expect("view")["turns"],
        "receipts_before_handoff": effect_count(&repo, run_id, "r32.effect_receipt"),
        "unknown_effects": before["unknown_effects"].as_array().map_or(0, Vec::len),
        "model_calls": counters.model.load(Ordering::SeqCst),
        "tool_calls": counters.tool.load(Ordering::SeqCst),
        "owner_before": before,
        "owner_release": close,
        "normal_controlled_close": true,
    }))
}

fn process_b(
    approved: &Path,
    run_root: &Path,
    run_id: &str,
    grant: &R32ExecutionGrant,
    manual_recovery: bool,
) -> Result<Value, String> {
    let authority = R32HostAuthority::open(approved).map_err(|error| error.to_string())?;
    let counters = CallCounters::default();
    let world = CompileWorld::load().map_err(|error| error.to_string())?;
    let mut repo = RunRepository::new(world.clone());
    repo.set_historical_access_context("sess-r32-a", "proj-r32-a");
    repo.enable_durable_store(run_root);
    let view = af_composition::durable_run::DurableRunStore::open_view_from_store(run_root, run_id)
        .map_err(|error| error.to_string())?;
    let state = af_composition::durable_takeover::verify_r32_facts(run_id, view.facts())
        .map_err(|error| error.to_string())?;
    let previous = state
        .current_owner()
        .ok_or("missing current R32 owner")?
        .clone();
    let release = state
        .releases
        .iter()
        .find(|release| release.owner_generation == previous.owner_generation)
        .ok_or("missing current R32 release")?
        .clone();
    let exit_receipt = authority
        .load_exit_receipt(run_root, &previous, &release)
        .map_err(|error| error.to_string())?;
    let restored = repo
        .recover_run_r32(run_id, handler(&counters), &authority, grant, &exit_receipt)
        .map_err(|error| error.to_string())?;
    if counters.model.load(Ordering::SeqCst) != 0 || counters.tool.load(Ordering::SeqCst) != 0 {
        return Err("takeover itself executed business work".to_owned());
    }
    if restored["recovery_blocked"] == true && !manual_recovery {
        let close = repo
            .close_execution_owner(run_id)
            .map_err(|error| error.to_string())?;
        return Ok(json!({
            "ok": true,
            "mode": "process-b-recovery-blocked",
            "pid": std::process::id(),
            "run_id": run_id,
            "restored": restored,
            "recovery_blocked": true,
            "automatic_retry": false,
            "model_calls": counters.model.load(Ordering::SeqCst),
            "tool_calls": counters.tool.load(Ordering::SeqCst),
            "owner_close": close,
        }));
    }
    if restored["recovery_blocked"] == true {
        let unknown = restored["unknown_effects"][0].clone();
        let occurrence = unknown["occurrence"].as_str().unwrap_or_default();
        let attempt = u32::try_from(unknown["attempt"].as_u64().unwrap_or_default())
            .map_err(|_| "Unknown attempt ordinal exceeds u32".to_owned())?;
        let resolved = repo
            .resolve_effect_recovery(run_id, occurrence, attempt)
            .map_err(|error| error.to_string())?;
        if !resolved {
            return Err("formal ManualRecoveryResolution was rejected".to_owned());
        }
    }
    let terminal = repo
        .advance_run(run_id, 64)
        .map_err(|error| error.to_string())?;
    if terminal.terminal.as_deref() != Some("succeeded") {
        let errors = repo.errors(run_id).ok();
        let outputs = repo.outputs(run_id).ok().map(|(bound, results)| {
            json!({
                "bound": bound.iter().map(|output| format!("{output:?}")).collect::<Vec<_>>(),
                "results": results.iter().map(|result| format!("{result:?}")).collect::<Vec<_>>(),
            })
        });
        return Err(format!(
            "restored run did not succeed: {terminal:?}; errors={errors:?}; outputs={outputs:?}"
        ));
    }
    let final_view = repo
        .r32_recovery_view(run_id)
        .map_err(|error| error.to_string())?;
    let historical_grant = repo
        .issue_historical_grant(run_id)
        .map_err(|error| error.to_string())?;
    let replay = replay_store_read_only(
        &world,
        run_root,
        run_id,
        None,
        None,
        Some(&historical_grant),
    )
    .map_err(|error| error.to_string())?;
    let close = repo
        .close_execution_owner(run_id)
        .map_err(|error| error.to_string())?;
    Ok(json!({
        "ok": true,
        "mode": "process-b",
        "pid": std::process::id(),
        "run_id": run_id,
        "restored": restored,
        "final": final_view,
        "terminal": terminal.terminal,
        "turns": repo.r32_recovery_view(run_id).expect("view")["turns"],
        "receipts": effect_count(&repo, run_id, "r32.effect_receipt"),
        "model_calls": counters.model.load(Ordering::SeqCst),
        "tool_calls": counters.tool.load(Ordering::SeqCst),
        "replay_turns": replay.turns_replayed,
        "replay_projection_hex": replay.final_projection_hex,
        "replay_outputs": replay.outputs,
        "replay_checkpoints": replay.checkpoints_checked.len(),
        "replay_handler_calls": replay.handler_calls,
        "owner_close": close,
        "manual_recovery": manual_recovery,
        "same_run_restore": true,
    }))
}

fn run() -> Result<Value, String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mode = args.first().map(String::as_str).unwrap_or_default();
    let approved = PathBuf::from(required(&args, "--approved-root")?);
    let run_root = PathBuf::from(required(&args, "--run-root")?);
    let run_id = required(&args, "--run-id")?;
    match mode {
        "process-a" => process_a(&approved, &run_root, &run_id, None),
        "unknown-a" => process_a(&approved, &run_root, &run_id, Some("after_dispatch")),
        "receipt-a" => process_a(&approved, &run_root, &run_id, Some("after_receipt")),
        "disk-ahead-a" => process_a(&approved, &run_root, &run_id, Some("post_disk")),
        "process-b" | "manual-recover-b" => {
            let grant_json = required(&args, "--grant-json")?;
            let grant_value: Value = serde_json::from_str(&grant_json)
                .map_err(|error| format!("invalid grant JSON: {error}"))?;
            let grant =
                R32ExecutionGrant::from_json(&grant_value).map_err(|error| error.to_string())?;
            if argument(&args, "--old-exit-pid").is_some()
                || argument(&args, "--old-exit-code").is_some()
            {
                return Err(
                    "caller-supplied old exit evidence is removed; a supervising parent must record Child::wait"
                        .to_owned(),
                );
            }
            process_b(
                &approved,
                &run_root,
                &run_id,
                &grant,
                mode == "manual-recover-b",
            )
        }
        _ => Err("mode must be process-a or process-b".to_owned()),
    }
}

fn main() {
    match run() {
        Ok(value) => println!("{value}"),
        Err(error) => {
            println!(
                "{}",
                json!({"ok": false, "error": error, "pid": std::process::id()})
            );
            std::process::exit(1);
        }
    }
}
