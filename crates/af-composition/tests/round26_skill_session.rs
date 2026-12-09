//! Round26 session-facing reusable Skill observation.
//!
//! New dedicated target using the delivered example asset. Verifies the
//! authoritative seal/list/occurrence session ops over the real managed run
//! and proves observation does not change the committed report. Does not
//! re-run earlier targets.

use af_composition::SessionManager;
use serde_json::{Value, json};

fn call(manager: &mut SessionManager, op: &str, params: impl std::borrow::Borrow<Value>) -> Value {
    let response = manager.dispatch(&json!({
        "request_id": format!("r26-{op}"),
        "op": op,
        "params": params.borrow(),
    }));
    assert_eq!(response["ok"], true, "{op}: {response}");
    response["data"].clone()
}

#[test]
fn delivered_skill_example_seals_runs_and_observes_without_mutating_facts() {
    let workflow_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/round26-skill-reuse.workflow.json"
    );
    let text = std::fs::read_to_string(workflow_path).expect("delivered workflow");
    let document: Value = serde_json::from_str(&text).expect("workflow json");
    let mut manager = SessionManager::load().expect("manager");

    let sealed = call(
        &mut manager,
        "skill.seal",
        json!({"skill": document["skills"][0].clone()}),
    );
    assert_eq!(sealed["digest"], document["skills"][0]["digest"]);
    assert_eq!(
        sealed["module_digest"],
        document["skills"][0]["module"]["digest"]
    );

    let listed = call(
        &mut manager,
        "skill.list",
        json!({"document": document.clone()}),
    );
    assert_eq!(listed["skills"].as_array().expect("skills").len(), 1);
    assert_eq!(listed["skills"][0]["id"], "organize-note");
    assert_eq!(
        listed["skills"][0]["requirements"]["capabilities"],
        json!(["note-model", "note-verify"])
    );

    call(
        &mut manager,
        "session.create",
        json!({"session_id": "round26-session-api"}),
    );
    call(
        &mut manager,
        "run.prepare",
        json!({
            "session_id": "round26-session-api",
            "run_id": "round26-session-run",
            "document": document.clone(),
            "inputs": {"task": "harbor log"}
        }),
    );
    let started = call(
        &mut manager,
        "run.start",
        json!({"session_id": "round26-session-api", "run_id": "round26-session-run"}),
    );
    assert_eq!(started["terminal"], "succeeded");
    let before = call(
        &mut manager,
        "run.report",
        json!({"session_id": "round26-session-api", "run_id": "round26-session-run"}),
    );

    let observed = call(
        &mut manager,
        "skill.occurrences",
        json!({"session_id": "round26-session-api", "run_id": "round26-session-run"}),
    );
    let rows = observed["skills"].as_array().expect("skill rows");
    assert_eq!(
        rows.len(),
        2,
        "two independent skill references: {observed}"
    );
    assert!(rows.iter().any(|row| row["params"]["tone"] == "formal"));
    assert!(rows.iter().any(|row| row["params"]["tone"] == "brief"));
    let mut model_outputs = Vec::new();
    for row in rows {
        let occurrences = row["instances"].as_array().expect("occurrences");
        assert!(!occurrences.is_empty(), "internal occurrences for {row}");
        for occurrence in occurrences {
            assert!(occurrence["node"].as_str().expect("node").contains("__"));
            assert!(
                !occurrence["occurrence"]
                    .as_str()
                    .expect("occurrence")
                    .is_empty()
            );
            assert_eq!(occurrence["outcome"], "succeeded");
            assert!(occurrence["origin"]["module"].as_str().is_some());
            if occurrence["role"] == "agent" {
                model_outputs.push(occurrence["output"].as_str().expect("output").to_owned());
            }
        }
    }
    model_outputs.sort();
    assert_eq!(
        model_outputs,
        vec![
            "thought:brief:harbor log".to_owned(),
            "thought:formal:harbor log".to_owned()
        ]
    );
    let after = call(
        &mut manager,
        "run.report",
        json!({"session_id": "round26-session-api", "run_id": "round26-session-run"}),
    );
    assert_eq!(
        after, before,
        "read-only observation must not change committed facts"
    );
}
