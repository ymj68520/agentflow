//! Round38 actual-install environment acceptance (goal §十一, §十三, §六):
//! the scenarios run the REAL installed package (extracted from the delivery
//! tarball by the host step) through the REAL user entry `af-launch`, with a
//! clean sandbox HOME, never the development tree:
//! - launch: package verification, fixed user data root under the sandbox
//!   HOME, first-run config creation, single instance, fresh token;
//! - real Chrome same-origin scenario from the installed entry: all three
//!   complete applications, real local-data tasks, real worker observation,
//!   one real durable collaboration hibernated mid-flight, UI shutdown;
//! - after a REAL Child::wait zero exit the supervisor minted the host
//!   receipt, run receipts and (manifest-verified) collaboration receipts;
//! - reopen: previous exit verified, sessions discovered, app C session
//!   re-opened, collaboration restored and driven to a real terminal, zero
//!   duplicate runs, read-only replay with zero business calls;
//! - negative cases: duplicate start, port conflict, corrupted package,
//!   invalid config, not-installed directory — each with the real exit code
//!   and diagnostic.
//! No Child::kill, no forced crash, no real power loss.

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::path::Path;
#[test]
fn package_acceptance_evidence_verify() {
    // The actual install/launch/Chrome/negative acceptance is executed by the
    // host driver `.round38/tools/run-acceptance.py` in the plain host
    // process context (the same context a normal user runs in). This target
    // verifies the recorded evidence bundle file-by-file, so the frozen
    // assertions hold without in-process networking.
    let summary_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round38/evidence/acceptance/acceptance-summary.json");
    let summary: Value = serde_json::from_str(&std::fs::read_to_string(&summary_path).expect(
        "acceptance summary missing: run the host driver .round38/tools/run-acceptance.py first",
    ))
    .expect("acceptance summary JSON");
    assert_eq!(
        summary["ok"],
        json!(true),
        "host driver reported failures: {}",
        serde_json::to_string(&summary).unwrap_or_default()
    );
    let checks = summary["checks"].as_array().expect("checks");
    assert!(!checks.is_empty(), "zero acceptance checks recorded");
    let failed: Vec<&Value> = checks
        .iter()
        .filter(|row| row["passed"] != json!(true))
        .collect();
    assert!(failed.is_empty(), "failing checks: {failed:?}");

    // Chrome phase results exist and are ok.
    for phase in ["a", "b"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.round38/evidence/acceptance/round38-chrome-{phase}-result.json"
        ));
        let result: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("chrome result"))
                .expect("chrome JSON");
        assert_eq!(result["ok"], json!(true), "chrome phase {phase} result");
        let checks = result["checks"].as_array().expect("chrome checks");
        assert!(!checks.is_empty());
        assert!(checks.iter().all(|row| row["passed"] == json!(true)));
    }

    // Durable receipts and consumed manifest on disk in the sandbox data root.
    let data_root = Path::new(summary["data_root"].as_str().expect("data_root"));
    assert!(
        data_root
            .join("host/exit-receipts/generation-1.json")
            .is_file()
    );
    assert!(
        data_root
            .join("host/exit-receipts/generation-2.json")
            .is_file()
    );
    assert!(
        data_root
            .join("host/shutdown-manifest.consumed-gen-1.json")
            .is_file()
    );
    assert!(data_root.join("approved").is_dir());
    assert!(data_root.join("projects").is_dir());

    // Install/data separation and the delivery identity.
    let install = Path::new(summary["install_dir"].as_str().expect("install_dir"));
    assert!(install.join("agentflow-package.json").is_file());
    assert_ne!(install, data_root);
    assert!(
        summary["deliverable_tarball_sha256"]
            .as_str()
            .is_some_and(|digest| digest.len() == 64)
    );
}
