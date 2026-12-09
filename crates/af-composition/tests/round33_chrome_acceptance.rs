//! Round33 real same-origin Chrome acceptance with a Rust parent that actually
//! supervises and reaps sequential af-bridge processes. No daemon/shell/network.

use af_composition::durable_run::{DurableRunStore, fact_digest};
use af_composition::durable_takeover::{R32HostAuthority, verify_r32_facts};
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

const APPROVED: &str = "target/agentflow-r32-studio/approved";
const RUN_ROOT: &str = "target/agentflow-r32-studio/approved/runs";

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

fn owner_and_release(
    run_id: &str,
) -> (
    af_composition::durable_takeover::R32OwnerFact,
    af_composition::durable_takeover::R32OwnerReleaseFact,
) {
    let view = DurableRunStore::open_view_from_store(Path::new(RUN_ROOT), run_id).expect("view");
    let state = verify_r32_facts(run_id, view.facts()).expect("facts");
    let owner = state.current_owner().expect("owner").clone();
    let release = state
        .releases
        .iter()
        .find(|release| release.owner_generation == owner.owner_generation)
        .expect("release")
        .clone();
    (owner, release)
}

struct ChromeScenario<'a> {
    token: &'a str,
    project: &'a str,
    run_a: &'a str,
    run_b: &'a str,
    original_session: Option<&'a str>,
}

fn run_chrome(phase: &str, bridge: &Bridge, work: &Path, scenario: &ChromeScenario<'_>) -> Value {
    let token = scenario.token;
    let project = scenario.project;
    let run_a = scenario.run_a;
    let run_b = scenario.run_b;
    let original_session = scenario.original_session;
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("editor/headless-studio-round33-persistent-agent.mjs");
    let result = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round33/logs")
        .join(format!("round33-chrome-{phase}-result.json"));
    let screenshot = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round33/evidence")
        .join(format!("round33-chrome-{phase}.png"));
    let mut command = Command::new("node");
    command
        .arg(script)
        .env("R33_PHASE", phase)
        .env("R33_BASE_URL", &bridge.base)
        .env("R33_TOKEN", token)
        .env("R33_PROJECT", project)
        .env("R33_RUN_A", run_a)
        .env("R33_RUN_B", run_b)
        .env("R33_RESULT_PATH", &result)
        .env("R33_SCREENSHOT", &screenshot)
        .env(
            "R33_CHROME_PROFILE",
            work.join(format!("chrome-profile-{phase}")),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if let Some(original_session) = original_session {
        command.env("R33_ORIGINAL_AGENT_SESSION", original_session);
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
    assert_eq!(evidence["ok"], true);
    assert_eq!(evidence["phase"], phase);
    let checks = evidence["checks"].as_array().expect("Chrome checks");
    assert!(!checks.is_empty(), "zero Chrome checks cannot pass");
    assert!(checks.iter().all(|row| row["passed"] == true));
    evidence
}

fn copy_tree(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).expect("sample directory");
    for entry in std::fs::read_dir(source).expect("sample source") {
        let entry = entry.expect("sample entry");
        let kind = entry.file_type().expect("sample file type");
        let destination = target.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &destination);
        } else {
            assert!(kind.is_file(), "no symlink samples");
            std::fs::copy(entry.path(), destination).expect("sample bytes");
        }
    }
}

fn latest_revision(directory: &Path) -> (u64, Value) {
    let (revision, path) = std::fs::read_dir(directory)
        .expect("revision directory")
        .map(|entry| {
            let path = entry.expect("revision entry").path();
            let revision = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<u64>().ok())
                .expect("numeric revision");
            (revision, path)
        })
        .max_by_key(|(revision, _)| *revision)
        .expect("at least one persistent revision");
    let value = serde_json::from_str(&std::fs::read_to_string(path).expect("revision bytes"))
        .expect("revision JSON");
    (revision, value)
}

#[test]
fn same_origin_chrome_restores_a_real_supervised_user_run() {
    let unique = std::process::id();
    let token = format!("r33-loopback-{unique}");
    let project = format!("r33-project-{unique}");
    let run_a = format!("r33-chrome-a-{unique}");
    let run_b = format!("r33-chrome-b-{unique}");
    let work = std::env::temp_dir().join(format!("agentflow-r33-chrome-{unique}"));
    let projects = work.join("projects");
    std::fs::create_dir_all(&projects).expect("project root");

    let mut bridge_a = start_bridge(&token, &projects);
    let evidence_a = run_chrome(
        "a",
        &bridge_a,
        &work,
        &ChromeScenario {
            token: &token,
            project: &project,
            run_a: &run_a,
            run_b: &run_b,
            original_session: None,
        },
    );
    let authority = R32HostAuthority::open(Path::new(APPROVED)).expect("authority");
    let (owner, release) = owner_and_release(&run_a);
    authority
        .observe_child_exit(Path::new(RUN_ROOT), &owner, &release, &mut bridge_a.child)
        .expect("real Bridge A Child::wait receipt");

    let mut bridge_b = start_bridge(&token, &projects);
    let original_session = evidence_a["original_agent_session"]
        .as_str()
        .expect("original AgentSession evidence");
    let evidence_b = run_chrome(
        "b",
        &bridge_b,
        &work,
        &ChromeScenario {
            token: &token,
            project: &project,
            run_a: &run_a,
            run_b: &run_b,
            original_session: Some(original_session),
        },
    );
    let exit = bridge_b.child.wait().expect("reap Bridge B");
    assert!(
        exit.success(),
        "Bridge B must close normally through the UI"
    );

    let samples = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round33/store-samples")
        .join(format!("chrome-{unique}"));
    copy_tree(
        &Path::new(RUN_ROOT).join(&run_a),
        &samples.join("recovered-run"),
    );
    copy_tree(
        &Path::new(RUN_ROOT).join(&run_b),
        &samples.join("independent-run"),
    );
    copy_tree(&projects.join(&project), &samples.join("user-project"));
    let scope = fact_digest(&format!(
        "agentflow.r33.outer\u{1f}studio-session\u{1f}{project}"
    ));
    copy_tree(
        &Path::new(APPROVED)
            .join("agent-sessions")
            .join(&scope)
            .join(fact_digest(original_session)),
        &samples.join("original-session-projections"),
    );
    copy_tree(
        &Path::new(APPROVED).join("profile-budgets").join(&scope),
        &samples.join("shared-profile-budget"),
    );
    let (session_revision, session_record) =
        latest_revision(&samples.join("original-session-projections"));
    assert!(session_revision > 0);
    assert_eq!(session_record["session_id"], original_session);
    assert_eq!(session_record["persistent"], true);
    assert_eq!(session_record["task_order"][0], run_a);
    assert_eq!(session_record["task_order"].as_array().unwrap().len(), 2);
    let (budget_revision, budget_record) = latest_revision(&samples.join("shared-profile-budget"));
    assert!(budget_revision > 0);
    assert_eq!(budget_record["outer_session"], "studio-session");
    assert_eq!(budget_record["project"], project);
    assert!(
        budget_record["model_calls"]
            .as_object()
            .unwrap()
            .values()
            .any(|count| count == 6)
    );
    assert!(
        !samples
            .join("recovered-run/.r32-host-authority.json")
            .exists()
    );
    assert!(!samples.join("recovered-run/.r32-host-exit-1.json").exists());
    assert!(evidence_a["checks"].as_array().unwrap().len() >= 6);
    assert!(evidence_b["checks"].as_array().unwrap().len() >= 8);
    assert!(
        evidence_b["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(
                |row| row["name"] == "foreign_agent_session_run_recovery_rejected"
                    && row["passed"] == true
            ),
        "Chrome B must explicitly reject recovery of a Run foreign to the current AgentSession"
    );
    let _ = std::fs::remove_dir_all(&work);
}
