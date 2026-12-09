//! Replay bundle export, new-process verification and tamper negatives.
//!
//! Verification never invokes a handler and never rebuilds a store. Every
//! negative mutates one bundle dimension and asserts a stable failure code,
//! covering the required cases: missing event, wrong order, cross-run mix,
//! version mismatch, payload tamper and duplicate event.

use std::collections::BTreeMap;
use std::process::Command;

use af_composition::{CompileWorld, RunRepository, WorkflowDocument, verify_bundle};
use serde_json::{Value, json};

const COMPOSE_BIN: &str = env!("CARGO_BIN_EXE_af-compose");

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse")
}

fn valid_bundle() -> Value {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = load("workflow-output");
    let inputs = BTreeMap::from([("topic".to_owned(), "tide".to_owned())]);
    let handle = repo
        .run_document(&document, &inputs, Some("bundle-run"))
        .expect("run");
    let text = repo
        .export_replay_bundle(&handle.run_id)
        .expect("bundle export");
    serde_json::from_str(&text).expect("bundle json")
}

fn verify(value: &Value) -> Result<af_composition::BundleVerification, String> {
    let world = CompileWorld::load().expect("world");
    verify_bundle(&world, &value.to_string()).map_err(|error| error.code().to_owned())
}

#[test]
fn exported_bundle_verifies_with_zero_handler_calls() {
    let bundle = valid_bundle();
    let verification = verify(&bundle).expect("verification");
    assert!(verification.all_checks_pass());
    assert_eq!(verification.handler_calls, 0);
    assert_eq!(verification.run_id, "bundle-run");
    assert!(verification.events >= 4);
    assert!(verification.checks.iter().all(|(_, ok)| *ok));
    // The bundle is explicit about what it is not.
    assert_eq!(bundle["cross_process_restore"], json!(false));
    assert_eq!(bundle["scope"], json!("in_process_read_only_replay_bundle"));
    assert_eq!(
        bundle["semantic_replay"],
        json!(af_composition::bundle::SEMANTIC_REPLAY_CROSS_PROCESS_BLOCKED)
    );
}

#[test]
fn semantic_replay_marker_tamper_is_rejected() {
    let mut bundle = valid_bundle();
    // Claiming cross-process semantic replay without the frozen payload
    // contracts must fail closed rather than silently upgrade maturity.
    bundle["semantic_replay"] = json!("SEMANTIC_REPLAY_CROSS_PROCESS_VERIFIED");
    let code = verify(&bundle).expect_err("upgraded marker must be rejected");
    assert_eq!(code, "bundle_claim_rejected");

    let mut dropped = valid_bundle();
    dropped
        .as_object_mut()
        .expect("object")
        .remove("semantic_replay");
    let code = verify(&dropped).expect_err("missing marker must be rejected");
    assert_eq!(code, "bundle_claim_rejected");
}

#[test]
fn missing_event_breaks_contiguity() {
    let mut bundle = valid_bundle();
    let journal = bundle["journal"].as_array_mut().expect("journal");
    journal.remove(1);
    let code = verify(&bundle).expect_err("must reject missing event");
    assert_eq!(code, "bundle_journal_rejected");
}

#[test]
fn reordered_events_are_rejected() {
    let mut bundle = valid_bundle();
    let journal = bundle["journal"].as_array_mut().expect("journal");
    journal.swap(1, 2);
    let code = verify(&bundle).expect_err("must reject reorder");
    assert_eq!(code, "bundle_journal_rejected");
}

#[test]
fn cross_run_envelope_mix_is_rejected() {
    let mut bundle = valid_bundle();
    let journal = bundle["journal"].as_array_mut().expect("journal");
    journal[1]["run_id"] = json!("run-from-another-session");
    let code = verify(&bundle).expect_err("must reject cross-run mix");
    assert_eq!(code, "bundle_cross_run_rejected");
}

#[test]
fn reducer_version_mismatch_is_rejected() {
    let mut bundle = valid_bundle();
    bundle["admission"]["reducer_revision"] = json!("reference-reducer-closure@99");
    let code = verify(&bundle).expect_err("must reject version mismatch");
    assert_eq!(code, "bundle_version_mismatch");
}

#[test]
fn payload_tamper_breaks_integrity() {
    let mut bundle = valid_bundle();
    let journal = bundle["journal"].as_array_mut().expect("journal");
    let digest = journal[1]["payload_digest_hex"]
        .as_str()
        .expect("digest")
        .to_owned();
    let flipped = digest
        .strip_prefix('0')
        .map_or_else(|| format!("0{}", &digest[1..]), |rest| format!("1{rest}"));
    journal[1]["payload_digest_hex"] = json!(flipped);
    let code = verify(&bundle).expect_err("must reject payload tamper");
    assert_eq!(code, "bundle_integrity_failed");
}

#[test]
fn duplicate_event_identity_is_rejected() {
    let mut bundle = valid_bundle();
    let journal = bundle["journal"].as_array_mut().expect("journal");
    let last = journal.last().expect("last event").clone();
    let count = journal.len();
    let mut duplicate = last;
    duplicate["seq"] = json!(count as u64 + 1);
    journal.push(duplicate);
    let code = verify(&bundle).expect_err("must reject duplicate event");
    assert_eq!(code, "bundle_journal_rejected");
}

#[test]
fn summary_run_record_is_refused_as_a_replay_input() {
    let world = CompileWorld::load().expect("world");
    let mut repo = RunRepository::new(world);
    let document = load("workflow-output");
    let inputs = BTreeMap::from([("topic".to_owned(), "tide".to_owned())]);
    let handle = repo
        .run_document(&document, &inputs, Some("record-run"))
        .expect("run");
    let record_text = repo.export_run_record(&handle.run_id).expect("run record");
    let code = verify_bundle(&CompileWorld::load().expect("world"), &record_text)
        .expect_err("summary record cannot be a replay input")
        .code()
        .to_owned();
    assert_eq!(code, "bundle_summary_only_refused");
}

#[test]
fn cli_bundle_then_replay_existing_round_trip_has_no_handlers() {
    let temp = std::env::temp_dir().join(format!("af-replay-bundle-{}.json", std::process::id()));
    let workflow = format!(
        "{}/examples/workflow-output.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let export = Command::new(COMPOSE_BIN)
        .args([
            "bundle",
            &workflow,
            "--input",
            "topic=tide",
            "--id",
            "cli-bundle-run",
            "--export",
            temp.to_str().expect("temp path"),
        ])
        .output()
        .expect("bundle command");
    assert!(
        export.status.success(),
        "bundle: {}",
        String::from_utf8_lossy(&export.stderr)
    );
    let stdout = String::from_utf8(export.stdout).expect("utf8");
    assert!(stdout.contains("bundle_scope=in_process_read_only_replay_bundle"));
    assert!(stdout.contains("cross_process_restore=false"));

    let verify = Command::new(COMPOSE_BIN)
        .args(["replay-existing", temp.to_str().expect("temp path")])
        .output()
        .expect("replay-existing command");
    assert!(
        verify.status.success(),
        "replay-existing: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let out = String::from_utf8(verify.stdout).expect("utf8");
    assert!(out.contains("handler_calls=0"));
    assert!(out.contains("verification=verified"));
    assert!(out.contains("cross_process_restore=false"));
    assert!(out.contains("no_store_restored_no_execution"));
    let _ = std::fs::remove_file(&temp);
}

#[test]
fn replay_existing_rejects_a_missing_bundle_file() {
    let output = Command::new(COMPOSE_BIN)
        .args(["replay-existing", "/nonexistent/af-bundle.json"])
        .output()
        .expect("command");
    assert!(!output.status.success());
}

#[test]
fn session_protocol_exports_bundles() {
    let mut manager = af_composition::SessionManager::load().expect("manager");
    let document = load("workflow-output");
    let create = manager.dispatch(
        &json!({"request_id": "c", "op": "session.create", "params": {"session_id": "s"}}),
    );
    assert_eq!(create["ok"], json!(true));
    let prepare = manager.dispatch(&json!({
        "request_id": "p",
        "op": "run.prepare",
        "params": {
            "session_id": "s",
            "document": serde_json::from_str::<Value>(&document.export()).expect("doc"),
            "inputs": {"topic": "tide"},
            "run_id": "session-bundle",
        }
    }));
    assert_eq!(prepare["ok"], json!(true), "{prepare}");
    let start = manager.dispatch(&json!({
        "request_id": "g", "op": "run.start",
        "params": {"session_id": "s", "run_id": "session-bundle"}
    }));
    assert_eq!(start["ok"], json!(true), "{start}");
    let bundle = manager.dispatch(&json!({
        "request_id": "b", "op": "run.export_bundle",
        "params": {"session_id": "s", "run_id": "session-bundle"}
    }));
    assert_eq!(bundle["ok"], json!(true), "{bundle}");
    assert_eq!(
        bundle["data"]["format"],
        json!("agentflow.replay-bundle.experimental")
    );
    assert_eq!(bundle["data"]["cross_process_restore"], json!(false));
    let replay = manager.dispatch(&json!({
        "request_id": "r", "op": "run.replay_existing",
        "params": {"session_id": "s", "run_id": "session-bundle"}
    }));
    assert_eq!(replay["ok"], json!(true), "{replay}");
    assert_eq!(replay["data"]["handler_calls"], json!(0));
    assert_eq!(replay["data"]["matches"], json!(true));
}
