//! Round39 P0 (`HISTORICAL_GRANT_AUTHORITY`) targeted suite: the durable
//! grant issuance disk-fallback introduced for the Round38 reopen must never
//! become a path where an ordinary session mints history authority for an
//! arbitrary run. The host store reader alone proves storage integrity, not
//! ownership. Covered here, entirely through the real SessionManager RPC
//! boundary:
//!
//! * legal reopen — the recorded owner session re-grants its own committed
//!   run from disk after its live repository is gone;
//! * legal collaboration — a child run bound by a real durable Round34
//!   delegation in the host session's own `(outer_session, project)` scope is
//!   grantable by that host session (the collaboration history replay entry);
//! * cross-session — a different session in a different project cannot mint
//!   a grant for a run it does not own and is not delegated (this exact call
//!   minted a valid grant before the Round39 fix);
//! * cross-project — a fresh project cannot reach the run either;
//! * forged association — a fabricated grant object still fails verification
//!   at the view/replay boundary.
//!
//! Zero real Provider, zero real MCP, zero external network, zero credential
//! reads. `FULL_WORKSPACE_REGRESSION = NOT_RUN_BY_POLICY`.

use std::collections::BTreeMap;
use std::path::Path;

use af_composition::{
    CompileWorld, SessionManager, WorkflowDocument,
    durable_collaboration::{
        CollabDelegationBoundFact, CollabDelegationFact, CollabFact, CollabOwnerFact,
        CollabSealFact, DurableCollaborationStore, deterministic_child_run_id,
    },
    durable_run::{DURABLE_GRANT_R31_ID, store_identity_for},
};
use serde_json::json;

fn load(name: &str) -> WorkflowDocument {
    let path = format!(
        "{}/examples/{name}.workflow.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(path).expect("workflow file");
    WorkflowDocument::parse(&text).expect("parse workflow")
}

fn rpc(
    mgr: &mut SessionManager,
    body: serde_json::Value,
) -> Result<serde_json::Value, (String, String)> {
    let response = mgr.dispatch(&body);
    if response["ok"] == json!(true) {
        Ok(response["data"].clone())
    } else {
        Err((
            response["error"]["code"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            response["error"]["message"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        ))
    }
}

/// Creates a session, enables the governance-approved durable sandbox, and
/// drives one `workflow-output` run to a committed terminal state.
fn commit_run(mgr: &mut SessionManager, session: &str, project: &str, run_id: &str) {
    rpc(
        mgr,
        json!({
            "op": "session.create",
            "params": {"session_id": session, "project_id": project}
        }),
    )
    .expect("create session");
    rpc(
        mgr,
        json!({
            "op": "run.durable.enable",
            "params": {"session_id": session}
        }),
    )
    .expect("enable durable");
    let doc = load("workflow-output");
    let doc_val: serde_json::Value = serde_json::from_str(&doc.export()).unwrap();
    rpc(
        mgr,
        json!({
            "op": "run.prepare",
            "params": {
                "session_id": session,
                "run_id": run_id,
                "document": doc_val,
                "inputs": {"topic": "round39-grant-authority"}
            }
        }),
    )
    .expect("prepare");
    rpc(
        mgr,
        json!({
            "op": "run.start",
            "params": {"session_id": session, "run_id": run_id}
        }),
    )
    .expect("start");
}

#[test]
fn r39_grant_authority_owner_reopen_cross_session_cross_project_forged() {
    let mut mgr = SessionManager::load().expect("session manager");
    let run_id = format!("r39-ga-{}", std::process::id());
    let run_sandbox = Path::new(af_composition::durable_run::DURABLE_STUDIO_R31_ROOT).join(&run_id);
    let _ = std::fs::remove_dir_all(&run_sandbox);

    // The owner session commits a durable run through the real RPC boundary.
    commit_run(&mut mgr, "sess-r39-owner", "proj-r39-owner", &run_id);

    // A brand-new manager simulates process reopen: the owner's live
    // repository is gone, only the committed disk store remains.
    let mut reopened = SessionManager::load().expect("reopened session manager");

    // 1. Legal owner reopen: the same session/project re-grants its own
    //    committed run through the disk fallback.
    rpc(
        &mut reopened,
        json!({
            "op": "session.create",
            "params": {"session_id": "sess-r39-owner", "project_id": "proj-r39-owner"}
        }),
    )
    .expect("recreate owner session");
    let owner_grant = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.grant",
            "params": {"session_id": "sess-r39-owner", "run_id": run_id}
        }),
    )
    .expect("owner reopen must grant its own committed run");
    assert_eq!(owner_grant["grant_id"], json!(DURABLE_GRANT_R31_ID));
    assert_eq!(owner_grant["session_id"], json!("sess-r39-owner"));
    assert_eq!(owner_grant["project_id"], json!("proj-r39-owner"));
    assert!(
        owner_grant["host_capability"]
            .as_str()
            .is_some_and(|cap| !cap.is_empty()),
        "the host seal must bind the grant"
    );

    // 2. Cross-session: a different session in a different project (with the
    //    same shared host store) must NOT be able to mint a grant for a run
    //    it does not own. Before the Round39 fix this exact call minted a
    //    fully valid grant, handing the token and host capability to the
    //    attacker session.
    rpc(
        &mut reopened,
        json!({
            "op": "session.create",
            "params": {"session_id": "sess-r39-stranger", "project_id": "proj-r39-stranger"}
        }),
    )
    .expect("create stranger session");
    let (code, _) = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.grant",
            "params": {"session_id": "sess-r39-stranger", "run_id": run_id}
        }),
    )
    .expect_err("cross-session grant issuance must be denied");
    assert_eq!(code, "historical_access_denied", "code={code}");

    // 3. The same denial holds for the read paths with no grant at all.
    for op in [
        "run.durable.view",
        "run.durable.facts",
        "run.durable.replay",
    ] {
        let (code, _) = rpc(
            &mut reopened,
            json!({
                "op": op,
                "params": {"session_id": "sess-r39-stranger", "run_id": run_id}
            }),
        )
        .expect_err("cross-session historical read must stay denied");
        assert_eq!(code, "historical_access_denied", "op {op} code={code}");
    }

    // 4. Forged association: a fabricated grant (guessed fields, fake token)
    //    must fail verification even when presented by any session.
    let (code, _) = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.view",
            "params": {
                "session_id": "sess-r39-stranger",
                "run_id": run_id,
                "grant": {
                    "grant_id": DURABLE_GRANT_R31_ID,
                    "run_id": run_id,
                    "session_id": "sess-r39-owner",
                    "project_id": "proj-r39-owner",
                    "store_identity": store_identity_for(&run_id),
                    "scope": "read_only_history_replay",
                    "token": "0000forged"
                }
            }
        }),
    )
    .expect_err("forged grant must be denied");
    assert_eq!(code, "historical_access_denied");

    // 5. The LEGAL grant still authorizes read-only replay — the owner's
    //    deliberately shared capability keeps working end to end.
    let replay = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.replay",
            "params": {"session_id": "sess-r39-owner", "run_id": run_id, "grant": owner_grant}
        }),
    )
    .expect("legal grant replay succeeds");
    assert_eq!(replay["handler_calls"], 0);
    assert_eq!(replay["provider_calls"], 0);
    assert_eq!(replay["cross_process_execution_restore"], "BLOCKED");

    let _ = std::fs::remove_dir_all(&run_sandbox);
}

#[test]
fn r39_grant_authority_collaboration_delegation_scope() {
    let mut mgr = SessionManager::load().expect("session manager");
    let unique = format!("{}", std::process::id());
    let outer = format!("sess-r39-collab-{unique}");
    let project = format!("proj-r39-collab-{unique}");
    let worker = format!("sess-r39-worker-{unique}");
    let worker_project = format!("proj-r39-worker-{unique}");
    let instance_id = format!("inst-r39-{unique}");
    let execution_id = format!("exec-r39-{unique}");

    // The collaboration host session enables its projection authority (the
    // product path for durable collaboration hosts).
    rpc(
        &mut mgr,
        json!({
            "op": "session.create",
            "params": {"session_id": outer, "project_id": project}
        }),
    )
    .expect("create host session");
    rpc(
        &mut mgr,
        json!({
            "op": "agent.orchestration.durable.list",
            "params": {"session_id": outer}
        }),
    )
    .expect("enable host projection authority");

    // A worker session commits a durable run whose id is the deterministic
    // child run id of a delegation from the host scope. Its recorded access
    // binding is the WORKER session — not the host.
    let child_run_id = deterministic_child_run_id(
        &outer,
        &project,
        &instance_id,
        &execution_id,
        &format!("del-r39-{unique}"),
    );
    let run_sandbox =
        Path::new(af_composition::durable_run::DURABLE_STUDIO_R31_ROOT).join(&child_run_id);
    let _ = std::fs::remove_dir_all(&run_sandbox);
    commit_run(&mut mgr, &worker, &worker_project, &child_run_id);

    // The host's durable collaboration instance: a real host-recorded seal,
    // owner acquisition, delegation record and delegation bound fact under
    // the host's own (outer_session, project) scope — the same fact chain
    // the product runtime writes.
    let authority = {
        let mut mgr2 = SessionManager::load().expect("manager");
        rpc(
            &mut mgr2,
            json!({
                "op": "session.create",
                "params": {"session_id": outer, "project_id": project}
            }),
        )
        .expect("recreate host session");
        rpc(
            &mut mgr2,
            json!({
                "op": "agent.orchestration.durable.list",
                "params": {"session_id": outer}
            }),
        )
        .expect("enable projection authority");
        drop(mgr2);
        af_composition::durable_takeover::R32HostAuthority::open_active_host_root()
            .expect("host authority")
    };
    let mut store =
        DurableCollaborationStore::open_or_create(&authority, &outer, &project, &instance_id)
            .expect("open collaboration store");
    let approved_root_digest =
        af_composition::durable_run::fact_digest(&authority.approved_root().to_string_lossy());
    let doc = load("workflow-output");
    store
        .record(CollabFact::Seal(CollabSealFact {
            instance_id: instance_id.clone(),
            execution_id: execution_id.clone(),
            outer_session: outer.clone(),
            project: project.clone(),
            approved_root_digest,
            grant_id: af_composition::durable_takeover::R34_GRANT_ID.to_owned(),
            document_canonical_json: doc.export(),
            document_digest: "r39-test-document-digest".to_owned(),
            binding_digest: "r39-test-binding-digest".to_owned(),
            bound_agents: Vec::new(),
            max_agents: 4,
            max_child_runs: 8,
        }))
        .expect("seal collaboration");
    let owner_id = authority.new_owner_id("r39-test");
    let pid = std::process::id();
    let fence = CollabOwnerFact::compute_fence(&instance_id, 1, &owner_id, pid, None);
    store
        .record(CollabFact::OwnerAcquire(CollabOwnerFact {
            instance_id: instance_id.clone(),
            owner_generation: 1,
            owner_id: owner_id.clone(),
            process_id: pid,
            previous_owner_generation: 0,
            previous_owner_id: None,
            previous_release_digest: None,
            old_exit_pid: None,
            old_exit_code: None,
            fence_digest: fence,
        }))
        .expect("acquire collaboration ownership");
    let delegation_id = format!("del-r39-{unique}");
    let reservation_id = format!("res-r39-{unique}");
    let input_digest = af_composition::durable_run::fact_digest("round39 delegation input");
    let content_digest = CollabDelegationFact::compute_content_digest(
        &instance_id,
        "task-r39",
        "task-r39",
        "step-r39",
        "worker",
        1,
        &instance_id,
        &child_run_id,
        &reservation_id,
        &input_digest,
        4,
        4,
        8,
    );
    store
        .record(CollabFact::DelegationRecord(CollabDelegationFact {
            delegation_id: delegation_id.clone(),
            instance_id: instance_id.clone(),
            parent_run_id: None,
            step_id: "task-r39".to_owned(),
            task_id: "task-r39".to_owned(),
            node: "step-r39".to_owned(),
            role: "worker".to_owned(),
            attempt_no: 1,
            submission_seq: 1,
            target_instance_id: instance_id.clone(),
            target_session_id: worker.clone(),
            child_run_id: child_run_id.clone(),
            reservation_id: reservation_id.clone(),
            depth: 1,
            input_text: "round39 delegation input".to_owned(),
            input_digest: input_digest.clone(),
            model_allowance: 4,
            tool_allowance: 4,
            max_turns: 8,
            content_digest,
        }))
        .expect("record delegation");
    store
        .record(CollabFact::DelegationBound(CollabDelegationBoundFact {
            delegation_id: delegation_id.clone(),
            instance_id: instance_id.clone(),
            child_run_id: child_run_id.clone(),
            child_store_identity: store_identity_for(&child_run_id),
            child_owner_generation: 1,
            reservation_id: reservation_id.clone(),
        }))
        .expect("bind delegation to child run");

    // Legal collaboration replay entry: the HOST session (whose scope holds
    // the delegation) mints a grant for the delegated child run even though
    // the run's access binding names the worker session.
    let mut reopened = SessionManager::load().expect("reopened manager");
    rpc(
        &mut reopened,
        json!({
            "op": "session.create",
            "params": {"session_id": outer, "project_id": project}
        }),
    )
    .expect("recreate host session");
    rpc(
        &mut reopened,
        json!({
            "op": "agent.orchestration.durable.list",
            "params": {"session_id": outer}
        }),
    )
    .expect("enable host projection authority");
    let collab_grant = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.grant",
            "params": {"session_id": outer, "run_id": child_run_id}
        }),
    )
    .expect("collaboration host must grant its delegated child run");
    assert_eq!(collab_grant["run_id"], json!(child_run_id));
    let replay = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.replay",
            "params": {"session_id": outer, "run_id": child_run_id, "grant": collab_grant}
        }),
    )
    .expect("collaboration grant replay succeeds");
    assert_eq!(replay["provider_calls"], 0);

    // A stranger session (no ownership, no delegation in its scope) still
    // cannot mint a grant for the same child run.
    rpc(
        &mut reopened,
        json!({
            "op": "session.create",
            "params": {"session_id": format!("sess-r39-outsider-{unique}"),
                       "project_id": format!("proj-r39-outsider-{unique}")}
        }),
    )
    .expect("create outsider session");
    let (code, _) = rpc(
        &mut reopened,
        json!({
            "op": "run.durable.grant",
            "params": {"session_id": format!("sess-r39-outsider-{unique}"), "run_id": child_run_id}
        }),
    )
    .expect_err("outsider grant issuance must be denied");
    assert_eq!(code, "historical_access_denied", "code={code}");

    let _ = std::fs::remove_dir_all(&run_sandbox);
}

// Keep the unused-import lint honest about the BTreeMap re-export.
#[allow(dead_code)]
fn _unused(_map: BTreeMap<String, String>) {}

// CompileWorld is exercised through run.prepare inside commit_run; the named
// import documents that dependency for readers.
#[allow(dead_code)]
fn _world_ready() {
    let _ = CompileWorld::load().expect("world");
}
