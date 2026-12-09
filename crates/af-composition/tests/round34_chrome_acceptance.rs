//! Round34 real same-origin Chrome acceptance with a Rust parent that actually
//! supervises and reaps sequential `af-bridge` processes via `Child::wait`.
//! No daemon, shell, provider, MCP, external network, or DOM fabrication.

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

#[allow(clippy::too_many_arguments)]
fn run_chrome(
    phase: &str,
    bridge: &Bridge,
    work: &Path,
    token: &str,
    project: &str,
    collab_id: &str,
    unauth_collab_id: &str,
    agents_json: Option<&str>,
) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("editor/headless-studio-round34-collaboration.mjs");
    let result = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round34/logs")
        .join(format!("round34-chrome-{phase}-result.json"));
    let screenshot = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round34/evidence")
        .join(format!("round34-chrome-{phase}.png"));
    let mut command = Command::new("node");
    command
        .arg(script)
        .env("R34_PHASE", phase)
        .env("R34_BASE_URL", &bridge.base)
        .env("R34_TOKEN", token)
        .env("R34_PROJECT", project)
        .env("R34_COLLAB_ID", collab_id)
        .env("R34_UNAUTH_COLLAB_ID", unauth_collab_id)
        .env("R34_RESULT_PATH", &result)
        .env("R34_SCREENSHOT", &screenshot)
        .env(
            "R34_CHROME_PROFILE",
            work.join(format!("chrome-profile-{phase}")),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(agents) = agents_json {
        command.env("R34_AGENTS_JSON", agents);
    }
    let status = command.status().expect("run real Chrome phase");
    assert!(
        status.success(),
        "Chrome phase {phase} failed; result={}",
        result.display()
    );
    let evidence: Value =
        serde_json::from_str(&std::fs::read_to_string(&result).expect("Chrome result bytes"))
            .expect("Chrome result JSON");
    assert_eq!(
        evidence["ok"], true,
        "Chrome phase {phase} checks failed: {evidence}"
    );
    assert_eq!(evidence["phase"], phase);
    let checks = evidence["checks"].as_array().expect("Chrome checks");
    assert!(!checks.is_empty(), "zero Chrome checks cannot pass");
    assert!(checks.iter().all(|row| row["passed"] == true));
    evidence
}

/// Copies store/project artifacts while strictly excluding any secret,
/// host-authority key, or signed exit-receipt material.
fn copy_sanitized_tree(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("sample directory");
    for entry in std::fs::read_dir(source).expect("sample source") {
        let entry = entry.expect("sample entry");
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with(".r32-host-authority")
            || name_str.starts_with(".r32-host-exit-")
            || name_str.starts_with(".r34-collab-exit-")
            || name_str.starts_with(".r32-tmp-")
            || name_str.starts_with(".r33-tmp-")
            || name_str.ends_with(".lock")
        {
            continue;
        }
        let kind = entry.file_type().expect("sample file type");
        let destination = target.join(name);
        if kind.is_dir() {
            copy_sanitized_tree(&entry.path(), &destination);
        } else {
            assert!(kind.is_file(), "no symlink samples");
            std::fs::copy(entry.path(), destination).expect("sample bytes");
        }
    }
}

#[test]
fn same_origin_chrome_executes_and_restores_durable_three_agent_collaboration() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id();
    let token = format!("r34-chrome-token-{unique}");
    let project = format!("r34-chrome-collab-proj-{unique}");
    let collab_id = format!("r34-chrome-collab-{unique}");
    let unauth_collab_id = format!("r34-chrome-unauth-{unique}");
    let work = std::env::temp_dir().join(format!("agentflow-r34-chrome-{unique}"));
    let projects = work.join("projects");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&projects).expect("projects dir");

    // === Bridge A + Chrome Phase A ===
    let mut bridge_a = start_bridge(&token, &projects);
    let phase_a = run_chrome(
        "a",
        &bridge_a,
        &work,
        &token,
        &project,
        &collab_id,
        &unauth_collab_id,
        None,
    );
    let agents_json = serde_json::to_string(&phase_a["agents"]).expect("agents json");

    // Real OS parent reaps Bridge A via Child::wait (exit 0) and records signed
    // exit receipts ONLY for `collab_id` and its nonterminal child Run B (leaving
    // `unauth_collab_id` without receipts to verify UI refusal in Phase B).
    let formal_root = formal_host_root_path().expect("formal root");
    let run_root = formal_host_run_root_path().expect("run root");
    let authority = R32HostAuthority::open_formal_host_root(&formal_root).expect("host authority");
    let exited = authority
        .reap_child(&mut bridge_a.child)
        .expect("real Bridge A Child::wait zero exit");
    let store_a = DurableCollaborationStore::open_existing(
        &authority,
        "studio-session",
        &project,
        &collab_id,
    )
    .expect("open primary collab store after phase A");
    let state_a = store_a.state();
    let owner_a = state_a.current_owner().expect("collab owner gen 1");
    let release_a = state_a.current_release().expect("collab release gen 1");
    authority
        .record_collab_exit_receipt_from_reaped(
            "studio-session",
            &project,
            &collab_id,
            owner_a.owner_generation,
            &owner_a.owner_id,
            owner_a.process_id,
            &owner_a.digest(),
            &release_a.digest(),
            &exited,
        )
        .expect("signed collab exit receipt");
    let mut run_a_id = String::new();
    let mut run_a_receipts_before = 0usize;
    for del_id in &state_a.delegation_order {
        let del = &state_a.delegations[del_id];
        if del.task_id == "step_a" {
            run_a_id = del.child_run_id.clone();
            let view = DurableRunStore::open_view_from_store(&run_root, &run_a_id).unwrap();
            run_a_receipts_before = verify_r32_facts(&run_a_id, view.facts())
                .unwrap()
                .effects
                .iter()
                .filter(|e| e.phase == "receipt")
                .count();
        }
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
                .expect("signed child run exit receipt");
        }
    }
    assert!(!run_a_id.is_empty() && run_a_receipts_before >= 1);

    // === Bridge B + Chrome Phase B ===
    let mut bridge_b = start_bridge(&token, &projects);
    let phase_b = run_chrome(
        "b",
        &bridge_b,
        &work,
        &token,
        &project,
        &collab_id,
        &unauth_collab_id,
        Some(&agents_json),
    );
    let exit_b = bridge_b.child.wait().expect("reap Bridge B");
    assert!(exit_b.success(), "Bridge B must exit cleanly via UI");

    // Verify Agent A completed business calls NEVER increased across handoff,
    // all 3 child Runs pass full Replay + Checkpoint+Tail with 0 handler calls,
    // and export sanitized store samples (zero secrets/capabilities/exit proofs).
    let store_b = DurableCollaborationStore::open_existing(
        &authority,
        "studio-session",
        &project,
        &collab_id,
    )
    .expect("open primary collab store after phase B");
    let state_b = store_b.state();
    assert_eq!(state_b.current_owner().unwrap().owner_generation, 2);
    assert_eq!(
        state_b.delegation_order.len(),
        3,
        "exact 3 child runs A, B, C"
    );

    let run_a_view_after = DurableRunStore::open_view_from_store(&run_root, &run_a_id).unwrap();
    let run_a_receipts_after = verify_r32_facts(&run_a_id, run_a_view_after.facts())
        .unwrap()
        .effects
        .iter()
        .filter(|e| e.phase == "receipt")
        .count();
    assert_eq!(
        run_a_receipts_after, run_a_receipts_before,
        "Agent A completed work must have zero repeated business calls"
    );

    let world = CompileWorld::load().expect("compile world");
    let sample_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round34/store-samples")
        .join(format!("chrome-collab-{unique}"));
    let _ = std::fs::remove_dir_all(&sample_root);
    copy_sanitized_tree(&projects.join(&project), &sample_root.join("user-project"));
    copy_sanitized_tree(
        store_b.root_path(),
        &sample_root.join("collaboration-store"),
    );
    let shared_budget_dir = formal_root.join("_shared_profile_budget_r34").join(
        af_composition::durable_budget::DurableSharedBudgetStore::outer_key(
            "studio-session",
            &project,
        ),
    );
    if shared_budget_dir.is_dir() {
        copy_sanitized_tree(
            &shared_budget_dir,
            &sample_root.join("shared-profile-budget"),
        );
    }
    for del_id in &state_b.delegation_order {
        let del = &state_b.delegations[del_id];
        let view = DurableRunStore::open_view_from_store(&run_root, &del.child_run_id).unwrap();
        let history = view.history_r31().unwrap();
        let grant = issue_historical_access_grant_with_host(
            &authority,
            &del.child_run_id,
            &history.access,
            &view.binding_digest_hex(),
        );
        let replay = replay_store_read_only(
            &world,
            &run_root,
            &del.child_run_id,
            None,
            None,
            Some(&grant),
        )
        .expect("full replay + checkpoint+tail");
        assert_eq!(replay.handler_calls, 0);
        assert!(replay.turns_replayed > 0);
        assert!(!replay.checkpoints_checked.is_empty());
        copy_sanitized_tree(
            &run_root.join(&del.child_run_id),
            &sample_root.join("child-runs").join(&del.task_id),
        );
    }

    assert!(phase_a["checks"].as_array().unwrap().len() >= 7);
    assert!(phase_b["checks"].as_array().unwrap().len() >= 6);
    assert!(
        phase_b["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "unauthorized_restore_refused_in_ui" && row["passed"] == true)
    );
    let _ = std::fs::remove_dir_all(&work);
}
