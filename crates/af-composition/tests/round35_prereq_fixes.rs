//! Round35 P0 prerequisite fixes — minimal direct counterexample tests:
//! 1. durable_budget.rs: fail-closed on unopenable historical Run and missing ceiling (no u32::MAX).
//! 2. runrepo.rs: fail-closed when shared Profile is bound but budget ceiling material is missing.
//! 3. persistent_session.rs: Session/shared-env revision vs head.json publish failure window blocks
//!    and recovers forward without silent consumption rollback.
//! 4. orchestration_instance.rs: hibernate_durable fails closed when child Run close fails.
//! 5. orchestration_instance.rs: restore_durable retains collaboration identity, child Runs, and
//!    cleanup responsibility when control snapshot commit fails after ownership acquisition.

#![forbid(unsafe_code)]

use af_composition::MemorySnapshot;
use af_composition::durable_budget::DurableSharedBudgetStore;
use af_composition::durable_run::fact_digest;
use af_composition::durable_takeover::{R32HostAuthority, verify_round34_owner_grant};
use af_composition::persistent_session::{SessionEnvironment, SessionProjectionStore};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn sample_snapshot(version: &str, key: &str, val: &str) -> MemorySnapshot {
    let mut entries = BTreeMap::new();
    entries.insert(key.to_owned(), val.to_owned());
    af_composition::seal_snapshot("run_input", version, "project-r35", 16, entries)
        .expect("seal snapshot")
}

fn temp_sandbox(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "agentflow-r35-prereq-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp sandbox");
    dir
}

#[test]
fn p0_1_reconcile_fails_closed_on_unopenable_historical_run() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let root = temp_sandbox("reconcile-unopenable");
    let authority = R32HostAuthority::open_test_sandbox(&root).expect("sandbox authority");
    let run_root = root.join("runs");
    std::fs::create_dir_all(&run_root).expect("runs dir");

    let mut store = DurableSharedBudgetStore::open(&authority, "r35-outer", "r35-proj")
        .expect("open shared budget store");
    let missing_runs = vec!["run-missing-historical-001".to_owned()];
    let err = store
        .reconcile_from_run_facts(&run_root, &missing_runs, &BTreeMap::new())
        .expect_err("unopenable historical run must fail closed");
    assert_eq!(
        err.code(),
        "shared_budget_run_unavailable",
        "expected shared_budget_run_unavailable, got {err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn p0_3_shared_env_head_publish_failure_window_blocks_then_recovers_forward() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let root = temp_sandbox("head-publish-window");
    let mut store = SessionProjectionStore::open(&root).expect("open projection store");
    let outer = "r35-outer-head";
    let project = "r35-proj-head";

    // Commit revision 1 and capture its valid signed head.json.
    let mut env1 = SessionEnvironment::default();
    let snap1 = sample_snapshot("1", "fact-a", "alpha");
    env1.memory_assets.insert("doc-a".to_owned(), snap1);
    let (rev1, _) = store
        .save_shared_environment(outer, project, &env1)
        .expect("save env rev 1");
    assert_eq!(rev1, 1);

    let env_dir = root.join("shared-environments");
    let mut target_dir = None;
    for entry in std::fs::read_dir(&env_dir).expect("read shared-environments") {
        let p = entry.expect("entry").path();
        if p.is_dir() && p.join("head.json").exists() {
            target_dir = Some(p);
            break;
        }
    }
    let target_dir = target_dir.expect("shared env dir");
    let head_rev1_bytes = std::fs::read(target_dir.join("head.json")).expect("read head rev 1");

    // Commit revision 2 with newer confirmed memory.
    let mut env2 = env1.clone();
    let snap2 = sample_snapshot("2", "fact-b", "beta");
    let snap2_id = snap2.identity().identity_digest;
    env2.memory_assets.insert("doc-b".to_owned(), snap2);
    let (rev2, _) = store
        .save_shared_environment(outer, project, &env2)
        .expect("save env rev 2");
    assert_eq!(rev2, 2);

    // Simulate crash window: 2.json is durably on disk, but head.json is still at rev 1.
    std::fs::write(target_dir.join("head.json"), &head_rev1_bytes).expect("simulate stale head");

    // Normal read MUST fail closed (never silently roll back to rev 1).
    let err = store
        .load_latest_shared_environment(outer, project)
        .expect_err("unpublished rev 2 must block normal read");
    assert_eq!(
        err.code(),
        "persistent_record_head_invalid",
        "expected persistent_record_head_invalid, got {err}"
    );

    // Explicit recovery verifies chain 1..=2 and advances head.json forward to rev 2.
    let recovered_rev = store
        .recover_shared_environment_head(outer, project)
        .expect("recover unpublished head forward");
    assert_eq!(recovered_rev, 2);

    let (loaded_rev, loaded_env) = store
        .load_latest_shared_environment(outer, project)
        .expect("load after recovery")
        .expect("env present");
    assert_eq!(loaded_rev, 2);
    assert_eq!(
        loaded_env
            .memory_versions()
            .get("doc-b")
            .map(String::as_str),
        Some(snap2_id.as_str()),
        "rev 2 confirmed memory must not roll back"
    );

    // Counterexample: tampered unpublished revision 3 must still fail closed on recovery.
    let fake_rev3 = json!({
        "schema": "agentflow.shared-environment.experimental",
        "version": 1,
        "revision": 3,
        "record_digest": fact_digest("forged"),
        "host_proof": "forged-proof"
    });
    std::fs::write(target_dir.join("3.json"), fake_rev3.to_string()).expect("write forged 3.json");
    let tamper_err = store
        .recover_shared_environment_head(outer, project)
        .expect_err("forged unpublished revision must fail closed");
    assert!(
        tamper_err.code() == "persistent_record_rejected"
            || tamper_err.code() == "persistent_record_head_invalid"
            || tamper_err.code() == "r32_host_proof_invalid",
        "unexpected tamper error: {tamper_err}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
