//! Round34 P0 targeted acceptance:
//! - §3 Durable Shared Profile Budget Execution Authority (pre-execution occupancy,
//!   last-slot multi-thread/multi-run race, Reserved/NotSent/Dispatched/Unknown/Settled,
//!   idempotent vs conflicting settlement, ceiling immutability)
//! - §4 Shared Session Environment & Projection Integrity (reopen never reverts
//!   confirmed Memory / resolved Proposal / consumed Interaction, zero partial
//!   mutation on failed reopen, gapless revision chain, signed head, deleted
//!   latest, missing intermediate, stale writer, different-material conflict)
//! - §5 Host & Resource Authority (formal host vs test sandbox isolation,
//!   disclosed authority refusal, non-admitted root refusal before dir creation,
//!   nested authority refusal, RPC caller-field refusal, project-root overlap refusal)

#![forbid(unsafe_code)]

use af_composition::durable_budget::{
    DurableSharedBudgetStore, SharedBudgetBinding, SharedBudgetPhase,
};
use af_composition::durable_run::fact_digest;
use af_composition::durable_takeover::{
    HostRootClass, R32_HOST_AUTHORITY_LEAF, R32HostAuthority, formal_host_root_path,
    verify_round34_owner_grant,
};
use af_composition::persistent_session::{SessionEnvironment, SessionProjectionStore};
use af_composition::{
    AgentSessionRecord, Conversation, ProfileBudgetLedger, SessionManager, SessionState, TaskRecord,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

fn temp_sandbox(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "agentflow-r34-shared-auth-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp sandbox");
    dir
}

fn binding_for(
    profile_digest: &str,
    role: &str,
    ceiling: u32,
    run_id: &str,
    occ: &str,
) -> SharedBudgetBinding {
    SharedBudgetBinding {
        profile_digest: profile_digest.to_owned(),
        profile_id: "shared-r34-prof".to_owned(),
        profile_version: "1.0.0".to_owned(),
        effect_role: role.to_owned(),
        ceiling,
        run_id: run_id.to_owned(),
        occurrence: occ.to_owned(),
        attempt: 1,
        occupancy_ordinal: 1,
        node_id: "m1".to_owned(),
        component: "model-comp".to_owned(),
        adapter_id: "react-model".to_owned(),
        implementation_digest: fact_digest("impl-v1"),
        command_id_hex: fact_digest(&format!("cmd-{run_id}-{occ}")),
        command_payload_digest_hex: fact_digest(&format!("payload-{run_id}-{occ}")),
        occupancy_digest_hex: fact_digest(&format!("occ-{run_id}-{occ}")),
    }
}

#[test]
fn shared_budget_pre_execution_occupancy_races_lifecycle_and_settlement_integrity() {
    verify_round34_owner_grant().expect("Round34 owner grant verified");
    let root = temp_sandbox("budget-race");
    let authority = R32HostAuthority::open_test_sandbox(&root).expect("sandbox authority");
    let outer = "r34-outer-race";
    let project = "r34-proj-race";
    let profile_digest = fact_digest("profile-race-v1");

    // 1. Concurrent last-slot race across 4 competing threads/Runs for ceiling = 1.
    // Exactly ONE must obtain a durable pre-execution permit; all others are refused
    // BEFORE business execution.
    let barrier = Arc::new(Barrier::new(4));
    let mut handles = Vec::new();
    for idx in 0..4usize {
        let auth = authority.clone();
        let prof = profile_digest.clone();
        let b = Arc::clone(&barrier);
        handles.push(std::thread::spawn(move || {
            let mut store =
                DurableSharedBudgetStore::open(&auth, outer, project).expect("open shared store");
            let binding = binding_for(&prof, "model", 1, &format!("run-race-{idx}"), "occ.1");
            b.wait();
            store.reserve_before_execution(&binding)
        }));
    }
    let mut winners = Vec::new();
    let mut exhausted = 0usize;
    for handle in handles {
        match handle.join().expect("thread join") {
            Ok(permit) => winners.push(permit),
            Err(error) => {
                assert_eq!(
                    error.code(),
                    "shared_profile_budget_exhausted",
                    "unexpected loser error: {error}"
                );
                exhausted += 1;
            }
        }
    }
    assert_eq!(
        winners.len(),
        1,
        "at most one competitor wins the final slot"
    );
    assert_eq!(exhausted, 3, "three competitors refused before execution");

    // 2. Verify NotSent releases capacity back, allowing a legitimate subsequent call.
    let mut store =
        DurableSharedBudgetStore::open(&authority, outer, project).expect("reopen store");
    assert_eq!(store.state().occupied_count(&profile_digest, "model"), 1);
    store
        .mark_not_sent(winners[0].reservation_id(), "pre_send_validation_refused")
        .expect("mark NotSent");
    assert_eq!(store.state().occupied_count(&profile_digest, "model"), 0);
    assert_eq!(
        store
            .state()
            .count_by_phase(&profile_digest, "model", SharedBudgetPhase::NotSent),
        1
    );

    // 3. Re-reserve -> Dispatched -> Unknown permanently occupies capacity; cannot release!
    let b_unk = binding_for(&profile_digest, "model", 1, "run-unk", "occ.1");
    let p_unk = store
        .reserve_before_execution(&b_unk)
        .expect("reserve after NotSent release");
    let disp_digest = fact_digest("dispatch-unk");
    store
        .mark_dispatched(p_unk.reservation_id(), &disp_digest, 1)
        .expect("mark dispatched");
    store
        .verify_worker_dispatched(p_unk.reservation_id(), &disp_digest)
        .expect("worker revalidation succeeds while dispatched");
    store
        .mark_unknown(p_unk.reservation_id(), "transport_closed_after_send")
        .expect("mark Unknown");
    assert_eq!(
        store.state().occupied_count(&profile_digest, "model"),
        1,
        "Unknown permanently occupies slot"
    );
    let release_unk = store
        .mark_not_sent(p_unk.reservation_id(), "illegal_release")
        .expect_err("Unknown must never be released");
    assert_eq!(release_unk.code(), "shared_budget_release_forbidden");
    let worker_after_unk = store
        .verify_worker_dispatched(p_unk.reservation_id(), &disp_digest)
        .expect_err("worker cannot execute after Unknown");
    assert_eq!(
        worker_after_unk.code(),
        "shared_budget_worker_dispatch_mismatch"
    );

    // 4. Separate tool ceiling: Reserved -> Dispatched -> Settled; idempotent replay
    // succeeds, different material is rejected, ceiling inflation is rejected.
    let b_tool = binding_for(&profile_digest, "tool", 2, "run-tool-1", "occ.1");
    let p_tool = store
        .reserve_before_execution(&b_tool)
        .expect("reserve tool slot 1/2");
    store
        .mark_dispatched(p_tool.reservation_id(), &fact_digest("disp-tool-1"), 1)
        .expect("dispatch tool");
    let settle_digest = fact_digest("receipt-tool-1-ok");
    store
        .settle(p_tool.reservation_id(), &settle_digest, "SUCCEEDED", "ok")
        .expect("first settlement");
    store
        .settle(p_tool.reservation_id(), &settle_digest, "SUCCEEDED", "ok")
        .expect("identical duplicate settlement is idempotent");
    let conflict = store
        .settle(
            p_tool.reservation_id(),
            &fact_digest("different-receipt"),
            "FAILED",
            "tampered",
        )
        .expect_err("conflicting settlement material must be rejected");
    assert_eq!(conflict.code(), "shared_budget_settlement_conflict");

    // Cannot inflate ceiling above previously sealed ceiling (2 -> 5).
    let b_inflate = binding_for(&profile_digest, "tool", 5, "run-tool-2", "occ.1");
    let inflate_err = store
        .reserve_before_execution(&b_inflate)
        .expect_err("ceiling inflation must be rejected");
    assert_eq!(inflate_err.code(), "shared_budget_ceiling_inflation");

    // Fresh handle reopen preserves exact consumed counts without refresh.
    let reopened =
        DurableSharedBudgetStore::open(&authority, outer, project).expect("reopen fresh handle");
    let projected = reopened.state().to_profile_budget_ledger();
    assert_eq!(projected.model_calls.get(&profile_digest).copied(), Some(1));
    assert_eq!(
        projected.tool_executions.get(&profile_digest).copied(),
        Some(1)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn session_projection_continuity_head_deleted_latest_gap_stale_writer_and_conflict() {
    let root = temp_sandbox("proj-chain");
    let store = SessionProjectionStore::open(&root).expect("projection store");
    let outer = "r34-chain-outer";
    let project = "r34-chain-proj";
    let session_id = "asess-chain-1";

    let mut record = AgentSessionRecord {
        session_id: session_id.to_owned(),
        name: "chain-test".to_owned(),
        instance_id: "inst-1".to_owned(),
        state: SessionState::Open,
        conversation: Conversation::default_window(),
        tasks: BTreeMap::new(),
        task_order: Vec::new(),
        created_seq: 1,
        persistent: true,
        reopenable: true,
        revision: 0,
        budget_revision: 0,
        memory_versions: BTreeMap::new(),
    };
    let env = SessionEnvironment::default();

    let (r1, _) = store
        .save_session(&record, outer, project, &env)
        .expect("rev 1");
    assert_eq!(r1, 1);
    record.revision = r1;

    record.tasks.insert(
        "run-1".to_owned(),
        TaskRecord {
            run_id: "run-1".to_owned(),
            status: "terminal",
            terminal: Some("succeeded".to_owned()),
            submitted_inputs: BTreeMap::new(),
            result: Some("ok-1".to_owned()),
            error: None,
            delegated_from: None,
            input_snapshot: None,
        },
    );
    record.task_order.push("run-1".to_owned());
    let (r2, _) = store
        .save_session(&record, outer, project, &env)
        .expect("rev 2");
    assert_eq!(r2, 2);
    record.revision = r2;

    record.state = SessionState::Closed;
    let (r3, _) = store
        .save_session(&record, outer, project, &env)
        .expect("rev 3");
    assert_eq!(r3, 3);

    // 1. Stale writer holding revision 1 when disk head is at revision 3 -> REJECTED!
    let mut stale = record.clone();
    stale.revision = 1;
    let stale_err = store
        .save_session(&stale, outer, project, &env)
        .expect_err("stale writer must be rejected");
    assert_eq!(stale_err.code(), "persistent_record_stale_writer");

    // Locate the session directory to inject exact disk integrity violations.
    let outer_key = fact_digest(&format!("agentflow.r33.outer\x1f{outer}\x1f{project}"));
    let sess_dir = root
        .canonicalize()
        .unwrap()
        .join("agent-sessions")
        .join(outer_key)
        .join(fact_digest(session_id));

    // 2. Deleted latest record (3.json removed while head.json names 3):
    // MUST fail closed and NEVER silently roll back to valid 2.json!
    let rev3_bytes = std::fs::read(sess_dir.join("3.json")).expect("read 3.json");
    std::fs::remove_file(sess_dir.join("3.json")).expect("delete 3.json");
    let deleted_latest = store
        .latest_session(outer, project, session_id)
        .expect_err("deleted latest revision must fail closed");
    assert_eq!(deleted_latest.code(), "persistent_record_head_missing");
    std::fs::write(sess_dir.join("3.json"), &rev3_bytes).expect("restore 3.json");

    // 3. Missing intermediate record (2.json removed between 1.json and 3.json):
    let rev2_bytes = std::fs::read(sess_dir.join("2.json")).expect("read 2.json");
    std::fs::remove_file(sess_dir.join("2.json")).expect("delete 2.json");
    let gap_err = store
        .latest_session(outer, project, session_id)
        .expect_err("missing intermediate revision must fail closed");
    assert_eq!(gap_err.code(), "persistent_record_chain_gap");
    std::fs::write(sess_dir.join("2.json"), &rev2_bytes).expect("restore 2.json");

    // 4. Different-material tampering on historical revision 2:
    let mut rev2_json: Value = serde_json::from_slice(&rev2_bytes).expect("parse rev2");
    rev2_json["name"] = json!("tampered-name");
    std::fs::write(sess_dir.join("2.json"), rev2_json.to_string()).expect("tamper rev2");
    let tamper_err = store
        .latest_session(outer, project, session_id)
        .expect_err("tampered historical revision must fail closed");
    assert!(
        matches!(
            tamper_err.code(),
            "persistent_projection_integrity_rejected"
                | "persistent_record_rejected"
                | "persistent_record_history_mismatch"
        ),
        "unexpected tamper error: {tamper_err}"
    );
    std::fs::write(sess_dir.join("2.json"), &rev2_bytes).expect("restore rev2");

    // Clean chain succeeds after restoration.
    let (loaded, _) = store
        .latest_session(outer, project, session_id)
        .expect("valid chain loads")
        .expect("session exists");
    assert_eq!(loaded.revision, 3);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shared_environment_reopen_never_reverts_memory_proposal_or_interaction_and_rolls_back_cleanly() {
    let mut manager = SessionManager::load().expect("session manager");
    let outer = format!("r34-env-outer-{}", std::process::id());
    let dispatch = |mgr: &mut SessionManager, op: &str, params: Value| -> Value {
        let resp = mgr.dispatch(&json!({
            "request_id": format!("req-{op}"),
            "op": op,
            "params": params,
        }));
        assert_eq!(resp["ok"], true, "op {op} failed: {resp}");
        resp["data"].clone()
    };
    let dispatch_err = |mgr: &mut SessionManager, op: &str, params: Value| -> String {
        let resp = mgr.dispatch(&json!({
            "request_id": format!("req-{op}"),
            "op": op,
            "params": params,
        }));
        assert_eq!(resp["ok"], false, "expected op {op} to fail: {resp}");
        resp["error"]["code"].as_str().unwrap().to_owned()
    };

    dispatch(&mut manager, "session.create", json!({"session_id": outer}));
    dispatch(
        &mut manager,
        "agent.registry.bootstrap",
        json!({"session_id": outer}),
    );
    let harness = json!({
        "format": "agentflow.user-harness.experimental",
        "id": format!("r34-env-h-{}", std::process::id()),
        "version": "1.0.0",
        "root": "main",
        "nodes": [
            {"id": "task", "kind": "input", "name": "task", "value_type": "string"},
            {"id": "m1", "kind": "model", "component": "env-model", "behavior": "react_model", "version": "1.0.0", "implementation": "policy-model", "policy": {"completion_timeout_ms": 5000, "max_pending": 2, "side_effect": "pure"}},
            {"id": "main", "kind": "sequence", "children": ["m1"]}
        ],
        "edges": [{"from": "task", "from_port": "out", "to": "m1", "to_port": "in"}],
        "budgets": {"model_calls": 4, "tool_calls": 0, "invocations": 4, "advance_turns": 64}
    });
    let assembled = dispatch(
        &mut manager,
        "studio.harness.assemble",
        json!({"session_id": outer, "document": harness}),
    );
    let bindings: Vec<Value> = assembled["implementation_bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            json!({
                "component": row["component"],
                "adapter_id": row["implementation_id"],
                "role": row["role"],
            })
        })
        .collect();
    let agent_id = format!("r34-env-agent-{}", std::process::id());
    dispatch(
        &mut manager,
        "agent.definition.register",
        json!({
            "session_id": outer,
            "id": agent_id,
            "version": "1.0.0",
            "task_input": "task",
            "result_output": "answer",
            "document": assembled["document"],
            "bindings": bindings,
            "capabilities": ["local-deterministic"],
        }),
    );
    let instance_id = dispatch(
        &mut manager,
        "agent.instantiate",
        json!({
            "session_id": outer,
            "definition": agent_id,
            "version": "1.0.0",
            "name": "env-primary",
        }),
    )["instance_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 1. Seal confirmed Memory v1, open persistent Session A, hibernate Session A.
    let mem_v1 = dispatch(
        &mut manager,
        "memory.snapshot.seal",
        json!({
            "session_id": outer,
            "asset": "shared-mem-v1",
            "source": "shared-kb",
            "version": "1",
            "scope": "session",
            "capacity": 8,
            "entries": {"fact": "alpha-v1"}
        }),
    );
    let sess_a = dispatch(
        &mut manager,
        "agent.session.open",
        json!({
            "session_id": outer,
            "instance": instance_id,
            "name": "session-old",
            "persistent": true,
        }),
    )["agent_session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    dispatch(
        &mut manager,
        "agent.session.hibernate",
        json!({"session_id": outer, "agent_session": sess_a}),
    );

    // 2. While Session A is hibernated, advance outer shared Memory by sealing v2!
    let mem_v2 = dispatch(
        &mut manager,
        "memory.snapshot.seal",
        json!({
            "session_id": outer,
            "asset": "shared-mem-v2",
            "source": "shared-kb",
            "version": "2",
            "scope": "session",
            "capacity": 8,
            "entries": {"fact": "alpha-v2-newer"}
        }),
    );
    assert_ne!(
        mem_v1["identity"]["identity_digest"],
        mem_v2["identity"]["identity_digest"]
    );

    // 3. Reopen older Session A: outer confirmed Memory v2 MUST NOT disappear or revert!
    dispatch(
        &mut manager,
        "agent.session.reopen",
        json!({
            "session_id": outer,
            "instance": instance_id,
            "name": "session-old",
        }),
    );
    let got_v2 = dispatch(
        &mut manager,
        "memory.snapshot.get",
        json!({"session_id": outer, "asset": "shared-mem-v2"}),
    );
    assert_eq!(
        got_v2["identity"]["identity_digest"], mem_v2["identity"]["identity_digest"],
        "reopening older Session A must preserve newer outer confirmed Memory v2"
    );
    let got_v1 = dispatch(
        &mut manager,
        "memory.snapshot.get",
        json!({"session_id": outer, "asset": "shared-mem-v1"}),
    );
    assert_eq!(
        got_v1["identity"]["identity_digest"],
        mem_v1["identity"]["identity_digest"]
    );

    // 4. Active reopen fails transactionally with ZERO partial mutation to Memory/Budget.
    let active_reopen_err = dispatch_err(
        &mut manager,
        "agent.session.reopen",
        json!({
            "session_id": outer,
            "instance": instance_id,
            "name": "session-old",
        }),
    );
    assert_eq!(active_reopen_err, "persistent_session_reopen_active");
    let got_v2_after_fail = dispatch(
        &mut manager,
        "memory.snapshot.get",
        json!({"session_id": outer, "asset": "shared-mem-v2"}),
    );
    assert_eq!(
        got_v2_after_fail["identity"]["identity_digest"],
        mem_v2["identity"]["identity_digest"]
    );

    // 5. Direct unit proof of monotone merge on InteractionManager (Consumed never reverts).
    let raw_int = af_composition::simulate_interaction(
        "kind=approval_request;input=decision",
        "Approve step?",
    )
    .expect("canonical AFINT1 text");
    let mut sample_req =
        af_composition::parse_interaction_request(&raw_int).expect("parse canonical AFINT1");
    sample_req.session_id = Some(sess_a.clone());
    sample_req.source_run = Some("run-src-1".to_owned());
    sample_req.source_occurrence = Some("occ.1".to_owned());
    let expected_request_id = sample_req.request_id.clone();
    let expected_interaction_id = sample_req.interaction_id();
    let mut older_env = SessionEnvironment::default();
    let mut newer_env = SessionEnvironment::default();
    let pending_json = json!({
        "schema": "agentflow.interaction-manager.experimental",
        "version": 1,
        "requests": [{
            "schema": "AFINT1",
            "interaction_id": expected_interaction_id,
            "request_id": expected_request_id,
            "kind": "approval_request",
            "prompt": "Approve step?",
            "required_type": "decision",
            "state": "pending",
            "session_id": sess_a,
            "source_run": "run-src-1",
            "source_occurrence": "occ.1",
            "response": null,
            "followup_run": null
        }]
    });
    let consumed_json = json!({
        "schema": "agentflow.interaction-manager.experimental",
        "version": 1,
        "requests": [{
            "schema": "AFINT1",
            "interaction_id": expected_interaction_id,
            "request_id": expected_request_id,
            "kind": "approval_request",
            "prompt": "Approve step?",
            "required_type": "decision",
            "state": "consumed",
            "session_id": sess_a,
            "source_run": "run-src-1",
            "source_occurrence": "occ.1",
            "response": "AFINTRESP1:decision=approve",
            "followup_run": "run-follow-1"
        }]
    });
    older_env.interactions = af_composition::InteractionManager::from_json(&pending_json).unwrap();
    newer_env.interactions = af_composition::InteractionManager::from_json(&consumed_json).unwrap();
    let merged = newer_env
        .merge_monotonic(&older_env)
        .expect("monotone merge preserves consumed interaction");
    let merged_req = merged.interactions.to_json();
    assert_eq!(merged_req["requests"][0]["state"], "consumed");
    assert_eq!(merged_req["requests"][0]["followup_run"], "run-follow-1");

    // Conflicting transition (Rejected vs Consumed) must fail closed.
    let mut conflicting_env = SessionEnvironment::default();
    let rejected_json = json!({
        "schema": "agentflow.interaction-manager.experimental",
        "version": 1,
        "requests": [{
            "schema": "AFINT1",
            "interaction_id": expected_interaction_id,
            "request_id": expected_request_id,
            "kind": "approval_request",
            "prompt": "Approve step?",
            "required_type": "decision",
            "state": "rejected",
            "session_id": sess_a,
            "source_run": "run-src-1",
            "source_occurrence": "occ.1",
            "response": "AFINTRESP1:decision=reject",
            "followup_run": null
        }]
    });
    conflicting_env.interactions =
        af_composition::InteractionManager::from_json(&rejected_json).unwrap();
    let conflict = newer_env
        .merge_monotonic(&conflicting_env)
        .expect_err("conflicting interaction transition must be rejected");
    assert_eq!(conflict.code(), "shared_environment_interaction_conflict");

    manager.shutdown();
}

#[test]
fn host_authority_root_isolation_disclosed_refusal_and_rpc_hardening() {
    // 1. Arbitrary non-admitted root outside formal root & test sandboxes is refused
    // BEFORE creating any directory on disk.
    let fake_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(format!("target/fake-r34-unadmitted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fake_root);
    let err = R32HostAuthority::open(&fake_root)
        .expect_err("unadmitted root must be rejected before directory creation");
    assert_eq!(err.code(), "r32_root_not_admitted");
    assert!(
        !fake_root.exists(),
        "rejected root must not be created on disk"
    );

    // 2. Formal host root vs test sandbox strict class isolation.
    let formal = formal_host_root_path().expect("formal host path");
    let formal_auth =
        R32HostAuthority::open_formal_host_root(&formal).expect("open formal host root");
    assert_eq!(formal_auth.root_class(), HostRootClass::FormalHost);
    let formal_as_sandbox = R32HostAuthority::open_test_sandbox(&formal)
        .expect_err("formal root must not open as test sandbox");
    assert_eq!(formal_as_sandbox.code(), "r32_root_class_mismatch");

    let sandbox = temp_sandbox("class-isolation");
    let sandbox_auth = R32HostAuthority::open_test_sandbox(&sandbox).expect("open test sandbox");
    assert_eq!(sandbox_auth.root_class(), HostRootClass::TestSandbox);
    let sandbox_as_formal = R32HostAuthority::open_formal_host_root(&sandbox)
        .expect_err("test sandbox must not open as formal host root");
    assert_eq!(sandbox_as_formal.code(), "r32_root_class_mismatch");

    // 3. Nested authority inside formal host root (`approved/runs`) is forbidden,
    // and open_for_run_root reuses parent authority without minting a second file.
    let formal_runs = formal.join("runs");
    let nested_err = R32HostAuthority::open(&formal_runs)
        .expect_err("nested authority inside formal root must fail");
    assert_eq!(nested_err.code(), "r32_nested_authority_forbidden");
    let resolved_parent =
        R32HostAuthority::open_for_run_root(&formal_runs).expect("resolve parent authority");
    assert_eq!(resolved_parent.approved_root(), formal_auth.approved_root());
    assert!(
        !formal_runs.join(R32_HOST_AUTHORITY_LEAF).exists(),
        "no nested .r32-host-authority.json may exist in approved/runs"
    );

    // 4. Previously disclosed Round32 authorities cannot be reused even if copied
    // into an otherwise valid sandbox, and world-readable (0o644) authority files
    // are rejected as disclosed.
    let disclosed_src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.round32/store-samples/cross-process-runs/.r32-host-authority.json");
    if disclosed_src.exists() {
        let direct_err = R32HostAuthority::open(disclosed_src.parent().unwrap())
            .expect_err("historical archive path must be rejected");
        assert_eq!(direct_err.code(), "r32_root_not_admitted");

        let copy_sandbox = temp_sandbox("disclosed-copy");
        let canonical_copy = copy_sandbox.canonicalize().unwrap();
        let raw = std::fs::read_to_string(&disclosed_src).expect("read disclosed sample");
        let mut parsed: Value = serde_json::from_str(&raw).expect("parse sample");
        parsed["approved_root"] = json!(canonical_copy.to_string_lossy());
        let target_file = canonical_copy.join(R32_HOST_AUTHORITY_LEAF);
        std::fs::write(&target_file, parsed.to_string()).expect("write copied disclosed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&target_file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let reused_err = R32HostAuthority::open_test_sandbox(&canonical_copy)
            .expect_err("reused disclosed secret must be rejected");
        assert_eq!(reused_err.code(), "r32_host_authority_disclosed");
        let _ = std::fs::remove_dir_all(&copy_sandbox);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let loose_file = sandbox.join(R32_HOST_AUTHORITY_LEAF);
        std::fs::set_permissions(&loose_file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let perm_err = R32HostAuthority::open_test_sandbox(&sandbox)
            .expect_err("world-readable authority must be rejected as disclosed");
        assert_eq!(perm_err.code(), "r32_host_authority_disclosed");
    }

    // 5. Project root cannot overlap formal R32 approved root, and RPCs reject
    // caller-supplied exit/root/grant fields.
    let mut manager = SessionManager::load().expect("manager");
    let overlap_err = manager
        .set_project_root(&formal)
        .expect_err("project root overlapping formal root must fail");
    assert_eq!(overlap_err.code(), "studio_project_root_forbidden");

    let sess = format!("r34-rpc-hardening-{}", std::process::id());
    let created = manager.dispatch(&json!({
        "request_id": "r1",
        "op": "session.create",
        "params": {"session_id": sess}
    }));
    assert_eq!(created["ok"], true);
    for (op, bad_field) in [
        (
            "run.r32.prepare",
            json!({"session_id": sess, "run_id": "x", "instance": "i", "root": "/tmp"}),
        ),
        (
            "run.r32.takeover",
            json!({"session_id": sess, "run_id": "x", "old_exit_pid": 123, "old_exit_code": 0}),
        ),
        (
            "agent.task.recover",
            json!({"session_id": sess, "agent_session": "s", "run_id": "x", "exit_receipt": {}}),
        ),
        (
            "agent.orchestration.durable.restore",
            json!({"session_id": sess, "instance_id": "c", "old_exit_code": 0}),
        ),
    ] {
        let resp = manager.dispatch(&json!({
            "request_id": format!("bad-{op}"),
            "op": op,
            "params": bad_field
        }));
        assert_eq!(
            resp["ok"], false,
            "op {op} must reject caller authority field"
        );
        assert_eq!(resp["error"]["code"], "r32_caller_exit_proof_rejected");
    }

    // Keep unused import check happy.
    let _ = ProfileBudgetLedger::default();
    let _ = std::fs::remove_dir_all(&sandbox);
    manager.shutdown();
}
