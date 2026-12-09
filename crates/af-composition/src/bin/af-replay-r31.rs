//! Round31 fresh-process read-only semantic Replay & Checkpoint+Tail binary
//! (`AF-R31-DURABLE-GRANT-001` items 3 & 4).
//!
//! Invoked as a brand-new OS process (Process B) after Process A has persisted
//! a run and exited. Reads ONLY from disk, verifies historical access grant,
//! re-compiles the persisted historical document & inputs, replays every turn
//! using `af_reference_interpreter` (`replay_turn` + `reducer::step(None)`),
//! verifies Checkpoint+Tail equivalence, and prints a structured JSON report.
//!
//! Strictly read-only: zero InvocationHandler, zero Model/Tool/Worker calls,
//! zero Provider/MCP/network calls, zero credential reads, never registers an
//! advanceable Run (`cross_process_execution_restore = "BLOCKED"`).

use af_composition::compile::CompileWorld;
use af_composition::durable_replay::{
    CheckpointFallbackPolicy, replay_store_read_only, verify_checkpoint_tail_from_encoded,
};
use af_composition::durable_run::HistoricalAccessGrant;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Err(err) = run(&args) {
        let out = serde_json::json!({
            "ok": false,
            "error": err,
            "cross_process_execution_restore": "BLOCKED",
            "handler_calls": 0,
            "provider_calls": 0,
            "mcp_calls": 0,
        });
        println!("{out}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut root: Option<PathBuf> = None;
    let mut run_id: Option<String> = None;
    let mut grant_json: Option<String> = None;
    let mut session_id: Option<String> = None;
    let mut project_id: Option<String> = None;
    let mut checkpoint_encoded: Option<String> = None;
    let mut allow_fallback = false;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--root" => {
                i += 1;
                root = args.get(i).map(PathBuf::from);
            }
            "--run-id" => {
                i += 1;
                run_id = args.get(i).cloned();
            }
            "--grant-json" => {
                i += 1;
                grant_json = args.get(i).cloned();
            }
            "--session-id" => {
                i += 1;
                session_id = args.get(i).cloned();
            }
            "--project-id" => {
                i += 1;
                project_id = args.get(i).cloned();
            }
            "--checkpoint-encoded" => {
                i += 1;
                checkpoint_encoded = args.get(i).cloned();
            }
            "--allow-checkpoint-fallback" => {
                allow_fallback = true;
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
        i += 1;
    }

    let root = root.ok_or_else(|| "missing --root".to_owned())?;
    let run_id = run_id.ok_or_else(|| "missing --run-id".to_owned())?;
    let grant = if let Some(raw) = grant_json {
        let v: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| format!("invalid --grant-json: {e}"))?;
        Some(HistoricalAccessGrant {
            grant_id: v["grant_id"].as_str().unwrap_or_default().to_owned(),
            run_id: v["run_id"].as_str().unwrap_or_default().to_owned(),
            session_id: v["session_id"].as_str().unwrap_or_default().to_owned(),
            project_id: v["project_id"].as_str().unwrap_or_default().to_owned(),
            store_identity: v["store_identity"].as_str().unwrap_or_default().to_owned(),
            scope: v["scope"].as_str().unwrap_or_default().to_owned(),
            token: v["token"].as_str().unwrap_or_default().to_owned(),
            host_capability: v["host_capability"].as_str().unwrap_or_default().to_owned(),
        })
    } else {
        None
    };

    let world = CompileWorld::load().map_err(|e| format!("compile_world_load: {e}"))?;

    if let Some(encoded_cp) = checkpoint_encoded {
        let policy = if allow_fallback {
            CheckpointFallbackPolicy::FallbackToFullReplayIfAllowed
        } else {
            CheckpointFallbackPolicy::StrictRefuseInvalid
        };
        let evidence = verify_checkpoint_tail_from_encoded(
            &world,
            &root,
            &run_id,
            session_id.as_deref(),
            project_id.as_deref(),
            grant.as_ref(),
            &encoded_cp,
            policy,
        )
        .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
        let out = serde_json::json!({
            "ok": true,
            "pid": std::process::id(),
            "mode": "checkpoint_tail_override",
            "checkpoint_turn_no": evidence.checkpoint_turn_no,
            "checkpoint_cursor": evidence.checkpoint_cursor,
            "tail_turns_replayed": evidence.tail_turns_replayed,
            "final_projection_hex": evidence.final_projection_hex,
            "matches_full_replay": evidence.matches_full_replay,
            "fell_back_to_full_replay": evidence.fell_back_to_full_replay,
            "rejected_reason": evidence.rejected_reason,
            "handler_calls": 0,
            "provider_calls": 0,
            "mcp_calls": 0,
            "cross_process_execution_restore": "BLOCKED",
        });
        println!("{out}");
        return Ok(());
    }

    let report = replay_store_read_only(
        &world,
        &root,
        &run_id,
        session_id.as_deref(),
        project_id.as_deref(),
        grant.as_ref(),
    )
    .map_err(|e| format!("{}: {}", e.code(), e.message()))?;

    let out = serde_json::json!({
        "ok": true,
        "pid": std::process::id(),
        "grant_id": report.grant_id,
        "run_id": report.run_id,
        "workflow": report.workflow,
        "format": report.format,
        "turns_replayed": report.turns_replayed,
        "scheduling_turns_replayed": report.scheduling_turns_replayed,
        "decisions_verified": report.decisions_verified,
        "final_projection_hex": report.final_projection_hex,
        "workflow_outcome": report.workflow_outcome,
        "outputs": report.outputs,
        "per_turn": report.per_turn.iter().map(|row| serde_json::json!({
            "turn_no": row.turn_no,
            "external_seq": row.external_seq,
            "processed_seq": row.processed_seq,
            "decisions_verified": row.decisions_verified,
            "projection_digest_hex": row.projection_digest_hex,
            "projection_matches": row.projection_matches,
        })).collect::<Vec<_>>(),
        "checkpoints_checked": report.checkpoints_checked.iter().map(|cp| serde_json::json!({
            "checkpoint_turn_no": cp.checkpoint_turn_no,
            "checkpoint_cursor": cp.checkpoint_cursor,
            "tail_turns_replayed": cp.tail_turns_replayed,
            "final_projection_hex": cp.final_projection_hex,
            "matches_full_replay": cp.matches_full_replay,
            "fell_back_to_full_replay": cp.fell_back_to_full_replay,
            "rejected_reason": cp.rejected_reason,
        })).collect::<Vec<_>>(),
        "handler_calls": report.handler_calls,
        "provider_calls": report.provider_calls,
        "mcp_calls": report.mcp_calls,
        "cross_process_execution_restore": report.cross_process_execution_restore,
        "registered_as_advanceable_run": report.registered_as_advanceable_run,
    });
    println!("{out}");
    Ok(())
}
