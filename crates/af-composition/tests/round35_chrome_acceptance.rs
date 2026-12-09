//! Round35 real same-origin Chrome acceptance for the application workbench.
//! A Rust parent supervises the af-bridge process via Child::wait.
//! Chrome opens an application example, loads its canvas, and verifies the
//! real Studio integration — no fixed handlers, static DOM, or hand-built receipts.

#![forbid(unsafe_code)]

use af_composition::durable_takeover::verify_round34_owner_grant;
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

fn run_chrome(bridge: &Bridge, work: &Path, token: &str, project: &str) -> Value {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("editor/headless-studio-round35-applications.mjs");
    let result = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round35/logs")
        .join("round35-chrome-applications-result.json");
    let screenshot = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round35/evidence")
        .join("round35-chrome-applications.png");
    let mut command = Command::new("node");
    command
        .arg(script)
        .env("R35_BASE_URL", &bridge.base)
        .env("R35_TOKEN", token)
        .env("R35_PROJECT", project)
        .env("R35_RESULT_PATH", &result)
        .env("R35_SCREENSHOT", &screenshot)
        .env("R35_CHROME_PROFILE", work.join("chrome-profile"))
        .stdin(Stdio::null())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    let status = command.status().expect("run real Chrome");
    assert!(status.success(), "Chrome acceptance failed");
    let evidence: Value =
        serde_json::from_str(&std::fs::read_to_string(&result).expect("Chrome result bytes"))
            .expect("Chrome result JSON");
    assert_eq!(evidence["ok"], true, "Chrome checks failed: {evidence}");
    let checks = evidence["checks"].as_array().expect("Chrome checks");
    assert!(!checks.is_empty(), "zero Chrome checks cannot pass");
    assert!(checks.iter().all(|row| row["passed"] == true));
    evidence
}

#[test]
fn same_origin_chrome_opens_application_example_and_loads_canvas() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let unique = std::process::id();
    let token = format!("r35-chrome-token-{unique}");
    let project = format!("r35-chrome-proj-{unique}");
    let work = std::env::temp_dir().join(format!("agentflow-r35-chrome-{unique}"));
    let projects = work.join("projects");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&projects).expect("projects dir");

    let mut bridge = start_bridge(&token, &projects);
    let evidence = run_chrome(&bridge, &work, &token, &project);

    // The Chrome scenario requests `/api/shutdown` through the real Studio
    // control. The parent then observes the genuine bridge exit status without
    // Child::kill, SIGKILL or a forced termination fallback.
    let exit = bridge
        .child
        .wait()
        .expect("reap Bridge after graceful shutdown");
    assert!(exit.success(), "Bridge did not exit cleanly: {exit}");
    assert!(evidence["ok"] == true);
    assert_eq!(evidence["bridgeShutdown"], true);

    let checks = evidence["checks"].as_array().unwrap();
    assert!(
        checks.len() >= 3,
        "at least selector + button + canvas + log checks"
    );
    std::fs::remove_dir_all(&work).expect("remove Chrome profile and project resources");
    assert!(!work.exists(), "Chrome/Bridge resources must be cleaned");
}
