//! Round37 minimal same-origin Chrome acceptance with sequential
//! Rust-supervised bridges: run-in-progress response, real backend state,
//! bounded-advance non-terminal + cancel wait, reconnect from the real
//! Session task list, multi-task isolation, and one real data-dependent
//! collaboration recovery. New small dedicated target. No Child::kill, forced
//! termination, fixed receipt, external Provider/MCP/network, or DOM-only
//! success claim.

#![forbid(unsafe_code)]

use af_composition::CompileWorld;
use af_composition::durable_collaboration::DurableCollaborationStore;
use af_composition::durable_replay::replay_store_read_only;
use af_composition::durable_run::{DurableRunStore, issue_historical_access_grant_with_host};
use af_composition::durable_takeover::{
    R32HostAuthority, formal_host_root_path, formal_host_run_root_path, verify_r32_facts,
    verify_round34_owner_grant,
};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

struct Bridge {
    child: Child,
    base: String,
}

fn start_bridge(token: &str, projects: &Path) -> Bridge {
    let mut child = Command::new(env!("CARGO_BIN_EXE_af-bridge"))
        .args(["--studio", "--port", "0", "--token", token, "--projects"])
        .arg(projects)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn af-bridge");
    let mut reader = BufReader::new(child.stdout.take().expect("bridge stdout"));
    let mut base = None;
    let mut studio = None;
    for _ in 0..4 {
        let mut line = String::new();
        assert_ne!(reader.read_line(&mut line).expect("bridge ready line"), 0);
        if let Some(value) = line.trim().strip_prefix("bridge_ready=") {
            base = Some(value.to_owned());
        }
        if let Some(value) = line.trim().strip_prefix("studio_url=") {
            studio = Some(value.to_owned());
        }
        if base.is_some() && studio.is_some() {
            break;
        }
    }
    let base = base.expect("bridge_ready");
    assert_eq!(studio.expect("studio_url"), format!("{base}/"));
    Bridge { child, base }
}

fn run_chrome(phase: &str, bridge: &Bridge, work: &Path, token: &str, collab_id: &str) -> Value {
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("editor/headless-studio-round37-product.mjs");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = root
        .join(".round37/logs")
        .join(format!("round37-chrome-{phase}-result.json"));
    let evidence = root.join(".round37/evidence");
    let mut command = Command::new("node");
    command
        .arg(script)
        .env("R37_PHASE", phase)
        .env("R37_BASE_URL", &bridge.base)
        .env("R37_TOKEN", token)
        .env("R37_SESSION_NAMESPACE", std::process::id().to_string())
        .env("R37_COLLAB_ID", collab_id)
        .env("R37_RESULT_PATH", &result)
        .env("R37_EVIDENCE_DIR", &evidence)
        .env(
            "R37_CHROME_PROFILE",
            work.join(format!("chrome-profile-{phase}")),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let status = command.status().expect("run real Chrome phase");
    assert!(
        status.success(),
        "Chrome phase {phase} failed: {}",
        result.display()
    );
    let evidence: Value =
        serde_json::from_str(&std::fs::read_to_string(&result).expect("Chrome result bytes"))
            .expect("Chrome result JSON");
    assert_eq!(
        evidence["ok"], true,
        "Chrome phase {phase} failed: {evidence}"
    );
    assert_eq!(evidence["bridgeShutdown"], true);
    assert_eq!(evidence["artifacts"]["phase"], phase);
    let checks = evidence["checks"].as_array().expect("Chrome checks");
    assert!(!checks.is_empty(), "zero Chrome checks cannot pass");
    assert!(checks.iter().all(|row| row["passed"] == true));
    evidence
}

fn receipt_count(run_root: &Path, run_id: &str) -> usize {
    let view = DurableRunStore::open_view_from_store(run_root, run_id).expect("child store");
    verify_r32_facts(run_id, view.facts())
        .expect("R32 facts")
        .effects
        .iter()
        .filter(|effect| effect.phase == "receipt")
        .count()
}

fn verify_replay_zero_calls(run_root: &Path, authority: &R32HostAuthority, run_ids: &[String]) {
    let world = CompileWorld::load().expect("world");
    for run_id in run_ids {
        let view = DurableRunStore::open_view_from_store(run_root, run_id).expect("run view");
        let history = view.history_r31().expect("history");
        let grant = issue_historical_access_grant_with_host(
            authority,
            run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        let replay = replay_store_read_only(&world, run_root, run_id, None, None, Some(&grant))
            .expect("read-only replay + checkpoint/tail");
        assert!(replay.turns_replayed > 0);
        assert!(!replay.checkpoints_checked.is_empty());
        assert_eq!(replay.handler_calls, 0);
        assert_eq!(replay.provider_calls, 0);
        assert_eq!(replay.mcp_calls, 0);
    }
}

#[test]
fn same_origin_chrome_round37_run_state_cancel_reconnect_isolation_and_recovery() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id();
    let token = format!("r37-chrome-token-{unique}");
    let collab_id = format!("r37-chrome-collab-{unique}");
    // The product opens projects with a unique per-open session id
    // (`-{openCount}` suffix, see product.js openApplicationProject), so the
    // collaboration store is scoped under that exact outer session.
    let outer_session = format!("studio-session-app-b-team-{unique}-1");
    let work = std::env::temp_dir().join(format!("agentflow-r37-chrome-{unique}"));
    let projects = work.join("projects");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&projects).expect("projects dir");

    let mut bridge_a = start_bridge(&token, &projects);
    let phase_a = run_chrome("a", &bridge_a, &work, &token, &collab_id);
    let formal_root = formal_host_root_path().expect("formal root");
    let run_root = formal_host_run_root_path().expect("run root");
    let authority = R32HostAuthority::open_formal_host_root(&formal_root).expect("authority");
    let exited = authority
        .reap_child(&mut bridge_a.child)
        .expect("real Bridge A Child::wait zero exit");
    let store_a = DurableCollaborationStore::open_existing(
        &authority,
        outer_session.as_str(),
        "app-b-team",
        &collab_id,
    )
    .expect("collaboration store A");
    let state_a = store_a.state();
    let owner_a = state_a.current_owner().expect("owner A");
    let release_a = state_a.current_release().expect("release A");
    eprintln!(
        "MINT_DEBUG outer={} collab={} owner_gen={} owner_pid={} exited_pid={} exit_code={:?}",
        outer_session,
        collab_id,
        owner_a.owner_generation,
        owner_a.process_id,
        exited.process_id(),
        exited.exit_code()
    );
    let receipt = authority
        .record_collab_exit_receipt_from_reaped(
            outer_session.as_str(),
            "app-b-team",
            &collab_id,
            owner_a.owner_generation,
            &owner_a.owner_id,
            owner_a.process_id,
            &owner_a.digest(),
            &release_a.digest(),
            &exited,
        )
        .expect("collab exit receipt");
    eprintln!(
        "MINT_DEBUG receipt_instance={} signature_len={}",
        receipt.instance_id,
        receipt.signature.len()
    );
    for delegation in state_a.delegations.values() {
        if let Ok(view) = DurableRunStore::open_view_from_store(&run_root, &delegation.child_run_id)
            && let Ok(r32) = verify_r32_facts(&delegation.child_run_id, view.facts())
            && let Some(owner) = r32.current_owner()
            && owner.process_id == exited.process_id()
            && let Some(release) = r32
                .releases
                .iter()
                .find(|row| row.owner_generation == owner.owner_generation)
        {
            authority
                .record_exit_receipt_from_reaped(&run_root, owner, release, &exited)
                .expect("child exit receipt");
        }
    }
    let run_a = phase_a["artifacts"]["collabRunA"]
        .as_str()
        .expect("collab run A")
        .to_owned();
    let run_b = phase_a["artifacts"]["collabRunB"]
        .as_str()
        .expect("collab run B")
        .to_owned();
    let receipts_before = receipt_count(&run_root, &run_a);

    let mut bridge_b = start_bridge(&token, &projects);
    let phase_b = run_chrome("b", &bridge_b, &work, &token, &collab_id);
    let exit_b = bridge_b
        .child
        .wait()
        .expect("reap Bridge B after graceful shutdown");
    assert!(exit_b.success(), "Bridge B must exit with code 0: {exit_b}");
    assert_eq!(
        phase_b["artifacts"]["collabRunA"],
        phase_a["artifacts"]["collabRunA"]
    );
    assert_eq!(
        phase_b["artifacts"]["collabRunB"],
        phase_a["artifacts"]["collabRunB"]
    );
    assert_eq!(
        receipt_count(&run_root, &run_a),
        receipts_before,
        "completed business must not repeat"
    );
    let run_c = phase_b["artifacts"]["collabRunC"]
        .as_str()
        .expect("collab run C")
        .to_owned();
    verify_replay_zero_calls(&run_root, &authority, &[run_a, run_b, run_c]);

    // Round37 recorded browser latencies must be real positive samples.
    let latencies = &phase_b["artifacts"]["latencies"];
    assert!(
        latencies["navigationMs"].as_u64().unwrap_or(0) > 0,
        "navigation latency must be recorded: {latencies}"
    );
    assert!(latencies["taskAdvanceMs"].as_u64().unwrap_or(0) > 0);
    assert!(latencies["statusQueryMs"].as_u64().unwrap_or(0) > 0);
    assert!(latencies["reopenMs"].as_u64().unwrap_or(0) > 0);
    assert!(
        phase_a["artifacts"]["runOne"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    // App C continuity across the reconnect: the Followup is a new Run in
    // the SAME persistent Session with the original history preserved.
    let session_one = phase_b["artifacts"]["sessionRunOne"]
        .as_str()
        .expect("session run one");
    let session_two = phase_b["artifacts"]["sessionRunTwo"]
        .as_str()
        .expect("session run two");
    assert_ne!(session_one, session_two, "Followup must create a new Run");
    std::fs::remove_dir_all(&work).expect("clean Chrome profiles and project resources");
    assert!(!work.exists());
}
