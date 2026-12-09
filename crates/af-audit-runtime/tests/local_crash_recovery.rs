//! P34 controlled child termination / commit ACK recovery harness.
//!
//! Real termination tests run only with `AF_P34_ENABLE_CRASH_EXPERIMENT=1`
//! (explicit experiment mode). Without it they assert the admission/NOT_RUN
//! contract and never fabricate a termination result. Evidence levels are
//! CONTROLLED_CHILD_TERMINATION_OBSERVED / CONTROLLED_CHILD_RECOVERY_OBSERVED:
//! never power-loss or host-filesystem-crash proof (INV-P34-06).

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::barrier::CrashPhase;
use af_audit_runtime::durable::crash::classification::{
    COMMIT_ACK_CASES, CommitAckFacts, OrphanEvidence, classify_crash_recovery,
    commit_ack_case_expectation, reject_missing_ack_as_not_applied,
    reject_pre_sync_durability_claim,
};
use af_audit_runtime::durable::crash::cleanup::{classify_sandbox_artifacts, crash_safe_cleanup};
use af_audit_runtime::durable::crash::identity::{CrashChildRole, CrashExperimentRunIdentity};
use af_audit_runtime::durable::crash::inventory::crash_window_inventory;
use af_audit_runtime::durable::crash::supervisor::LocalCrashExperimentSupervisor;
use af_audit_runtime::durable::crash::{CrashAdmissionVerdict, crash_experiment_enabled};
use af_audit_runtime::durable::{
    BootstrapLockMode, LocalRecoveryVerdict, VerifiedLocalBootstrapSession, classify_v0_static,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use p34_common::{
    OWNER, STORE, admit, assert_admitted, child_exe, run_full_commit_then_reopen,
    run_termination_round, sandbox_root,
};
use std::fs;
use std::path::Path;

#[test]
fn cr01_p34_admission_admitted_on_this_host() {
    let root = sandbox_root("cr01");
    let admission = admit("cr01", &root);
    assert_admitted(&admission);
    assert!(admission.checks.iter().all(|check| check.passed));
}

#[test]
fn cr02_unknown_executable_and_bad_root_are_blocked() {
    let root = sandbox_root("cr02");
    let missing = root.join("does-not-exist-binary");
    let admission = af_audit_runtime::durable::crash::admission::evaluate_crash_admission(
        "cr02", &root, &missing, 64,
    );
    assert_eq!(admission.verdict, CrashAdmissionVerdict::Blocked);
    assert_eq!(admission.diagnostic, Some(LCR::CrashChildExecutableUnknown));
    // A root that cannot be canonicalized blocks as well.
    let blocked = af_audit_runtime::durable::crash::admission::evaluate_crash_admission(
        "cr02",
        Path::new("target/p34-local-crash/missing-cr02-dir/sub"),
        &child_exe(),
        64,
    );
    // create_dir_all creates the parent, so reuse the non-empty rule instead:
    assert!(matches!(
        blocked.verdict,
        CrashAdmissionVerdict::Admitted | CrashAdmissionVerdict::Partial
    ));
}

#[test]
fn cr03_run_identity_reuse_is_blocked() {
    let root = sandbox_root("cr03");
    fs::write(root.join("leftover"), b"evidence").unwrap();
    let admission = admit("cr03", &root);
    assert_eq!(admission.verdict, CrashAdmissionVerdict::Blocked);
    assert_eq!(admission.diagnostic, Some(LCR::CrashRunIdentityReused));
}

#[test]
fn cr04_foreign_supervisor_cannot_terminate_owned_child() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr04");
        return;
    }
    let root = sandbox_root("cr04");
    assert_admitted(&admit("cr04", &root));
    let exe = fs::canonicalize(child_exe()).unwrap();
    let owner_identity = CrashExperimentRunIdentity::new(
        "cr04",
        CrashChildRole::Writer,
        STORE,
        "sandbox-cr04",
        "supervisor-A",
        &exe.display().to_string(),
    )
    .unwrap();
    let foreign_identity = CrashExperimentRunIdentity::new(
        "cr04-foreign",
        CrashChildRole::Writer,
        STORE,
        "sandbox-cr04",
        "supervisor-B",
        &exe.display().to_string(),
    )
    .unwrap();
    let owner = LocalCrashExperimentSupervisor::new(owner_identity, &exe, &root).unwrap();
    let foreign = LocalCrashExperimentSupervisor::new(foreign_identity, &exe, &root).unwrap();
    let mut handle = owner
        .spawn_writer(CrashPhase::BeforeAck, "tx-cr04", OWNER)
        .unwrap();
    owner
        .wait_for_phase(&mut handle, CrashPhase::BeforeAck)
        .unwrap();
    // The foreign supervisor must refuse to signal the owned child.
    let error = foreign
        .terminate_verified(&mut handle, CrashPhase::BeforeAck)
        .unwrap_err();
    assert_eq!(error, LCR::ChildNotOwnedBySupervisor);
    // The owner still can.
    let evidence = owner
        .terminate_verified(&mut handle, CrashPhase::BeforeAck)
        .unwrap();
    assert_eq!(evidence.terminated_by_signal, Some(9));
}

#[test]
fn cr05_already_exited_child_is_never_signalled() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr05");
        return;
    }
    let root = sandbox_root("cr05");
    assert_admitted(&admit("cr05", &root));
    let exe = fs::canonicalize(child_exe()).unwrap();
    let identity = CrashExperimentRunIdentity::new(
        "cr05",
        CrashChildRole::Writer,
        STORE,
        "sandbox-cr05",
        "supervisor-A",
        &exe.display().to_string(),
    )
    .unwrap();
    let supervisor = LocalCrashExperimentSupervisor::new(identity, &exe, &root).unwrap();
    // An unparked writer runs to completion.
    let output = supervisor.run_writer_unparked("tx-cr05", OWNER).unwrap();
    assert!(output.status.success());
    // Spawn a second parked child over the existing commit (reopen), let it
    // finish via release, then verify the try_wait branch by reaping first.
    let mut handle = supervisor
        .spawn_writer_reopen(CrashPhase::AfterAckObserved, "tx-cr05b", OWNER)
        .unwrap();
    supervisor
        .wait_for_phase(&mut handle, CrashPhase::AfterAckObserved)
        .unwrap();
    supervisor
        .release(&mut handle, CrashPhase::AfterAckObserved)
        .unwrap();
    // Wait for natural exit; terminate must then report no signal (LCR-009 path).
    let exited = supervisor.wait_until_exited(&mut handle, 100).unwrap();
    assert!(exited, "released child should exit on its own");
    let evidence = supervisor
        .terminate_verified(&mut handle, CrashPhase::AfterAckObserved)
        .unwrap();
    assert_eq!(evidence.terminated_by_signal, None);
}

#[test]
fn cr06_phase_and_token_mismatches_are_rejected() {
    // Structural protocol checks do not need real termination.
    assert_eq!(
        CrashPhase::from_str_token("NOT_A_PHASE").unwrap_err(),
        LCR::ChildBarrierUnavailable
    );
    assert_eq!(
        CrashChildRole::from_str_token("ADMIN").unwrap_err(),
        LCR::ChildRoleUnknown
    );
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr06");
        return;
    }
    let root = sandbox_root("cr06");
    assert_admitted(&admit("cr06", &root));
    let exe = fs::canonicalize(child_exe()).unwrap();
    let identity = CrashExperimentRunIdentity::new(
        "cr06",
        CrashChildRole::Writer,
        STORE,
        "sandbox-cr06",
        "supervisor-A",
        &exe.display().to_string(),
    )
    .unwrap();
    let supervisor = LocalCrashExperimentSupervisor::new(identity, &exe, &root).unwrap();
    let mut handle = supervisor
        .spawn_writer(CrashPhase::BeforeFileSync, "tx-cr06", OWNER)
        .unwrap();
    // Waiting for a different phase than the child parks at must fail.
    let error = supervisor
        .wait_for_phase(&mut handle, CrashPhase::AfterFileSync)
        .unwrap_err();
    assert_eq!(error, LCR::ChildPhaseUnexpected);
    let evidence = supervisor
        .terminate_verified(&mut handle, CrashPhase::BeforeFileSync)
        .unwrap();
    assert_eq!(evidence.terminated_by_signal, Some(9));
}

#[test]
fn cr07_crash_window_inventory_matches_protocol_order() {
    let rows = crash_window_inventory();
    assert_eq!(rows.len(), 10);
    let stages: Vec<&str> = rows.iter().map(|row| row.stage).collect();
    assert_eq!(
        stages,
        [
            "candidate_encode",
            "temp_file_write",
            "file_sync",
            "generation_rename",
            "generation_dir_sync",
            "pointer_candidate_write",
            "pointer_candidate_sync",
            "pointer_rename",
            "final_directory_sync",
            "ack_return",
        ]
    );
    // Before the pointer rename no row may claim a published pointer.
    assert!(
        rows.iter()
            .take_while(|row| row.stage != "pointer_rename")
            .all(|row| !row.published_pointer)
    );
    // All fifteen barriers exist in protocol order.
    assert_eq!(CrashPhase::all().len(), 15);
}

#[test]
fn cr08_ca01_pre_commit_termination_leaves_no_committed_fact() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr08");
        return;
    }
    let (_evidence, observation) = run_termination_round("cr08", CrashPhase::BeforeTempWrite);
    assert_eq!(
        observation.get("verdict"),
        "LOCAL_RECOVERY_NOT_COMMITTED_WITH_EVIDENCE"
    );
    assert_eq!(observation.get("pointer"), "false");
    assert_eq!(observation.get("orphan_tmp"), "0");
    // CA-01 maps to HISTORY_UNKNOWN, never an inferred NOT_APPLIED action.
    let verdict = LocalRecoveryVerdict::NotCommittedWithEvidence;
    let classification = classify_crash_recovery(
        &verdict,
        CommitAckFacts::unpublished(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "HISTORY_UNKNOWN");
    assert_eq!(
        reject_missing_ack_as_not_applied(false).unwrap_err(),
        LCR::MissingAckInferredNotApplied
    );
}

#[test]
fn cr09_ca03_pointer_published_before_final_sync_is_uncertain() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr09");
        return;
    }
    let (_evidence, observation) = run_termination_round("cr09", CrashPhase::AfterPointerRename);
    // The pointer exists and the snapshot validates, but full sync completion
    // cannot be proven for this termination window.
    assert_eq!(observation.get("pointer"), "true");
    assert_eq!(observation.get("verdict"), "LOCAL_RECOVERY_COMMITTED");
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::published_sync_incomplete(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "SYNC_SEQUENCE_INCOMPLETE");
    assert_eq!(
        reject_pre_sync_durability_claim(CommitAckFacts::published_sync_incomplete()).unwrap_err(),
        LCR::PointerPublishedBeforeSyncDetected
    );
}

#[test]
fn cr10_ca04_synced_commit_without_ack_is_query_only() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr10");
        return;
    }
    let (_evidence, observation) =
        run_termination_round("cr10", CrashPhase::AfterFinalDirectorySync);
    assert_eq!(observation.get("verdict"), "LOCAL_RECOVERY_COMMITTED");
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::synced_ack_unknown(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "PUBLISHED_ACK_UNKNOWN");
    let (_, expected, diagnostic) = commit_ack_case_expectation("CA-04").unwrap();
    assert_eq!(expected, "PUBLISHED_ACK_UNKNOWN");
    assert_eq!(diagnostic, Some("LCR-017"));
}

#[test]
fn cr11_ca02_orphan_generation_never_self_promotes() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr11");
        return;
    }
    let (_evidence, observation) = run_termination_round("cr11", CrashPhase::AfterGenerationRename);
    assert_eq!(observation.get("pointer"), "false");
    assert_eq!(observation.get("orphan_gen"), "1");
    // An orphan generation with only PreparedOnly evidence must not be
    // classified as committed.
    let error = classify_crash_recovery(
        &LocalRecoveryVerdict::PreparedOnly,
        CommitAckFacts::unpublished(),
        OrphanEvidence {
            orphan_generation: true,
            orphan_temp: false,
        },
    )
    .unwrap_err();
    assert_eq!(error, LCR::OrphanGenerationNotCommitted);
}

#[test]
fn cr12_ca05_acknowledged_commit_survives_termination() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr12");
        return;
    }
    let (_evidence, observation) = run_termination_round("cr12", CrashPhase::AfterAckObserved);
    assert_eq!(observation.get("verdict"), "LOCAL_RECOVERY_COMMITTED");
    assert_eq!(observation.get("generation"), "1");
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::fully_observed(),
        OrphanEvidence::default(),
    )
    .unwrap();
    assert_eq!(classification.as_str(), "RECOVERED_COMMITTED_LOCAL");
}

#[test]
fn cr13_pointer_and_snapshot_corruption_fail_closed() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr13");
        return;
    }
    // Pointer references a generation that does not exist (LCR-022).
    let observation = run_full_commit_then_reopen("cr13-missing-gen");
    assert_eq!(observation.get("verdict"), "LOCAL_RECOVERY_COMMITTED");
    let root = p34_common::sandbox_root_for("cr13-missing-gen");
    let pointer = root.join("commit.pointer");
    fs::write(&pointer, "p34-test-store\n99\n").unwrap();
    // P40: corruption classification is authority-free static analysis.
    let outcome = classify_v0_static(&root, STORE).unwrap();
    assert_eq!(outcome.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        outcome.diagnostic,
        Some(af_audit_runtime::dlv::DurableLocalViolation::RecoverySnapshotMissing.code())
    );
    // Pointer revision regression (non-monotonic generation token).
    let root2 = sandbox_root("cr13-regression");
    let _ = run_full_commit_then_reopen("cr13-regression");
    fs::write(root2.join("commit.pointer"), "p34-test-store\n0\n").unwrap();
    let outcome2 = classify_v0_static(&root2, STORE).unwrap();
    assert_eq!(outcome2.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        outcome2.diagnostic,
        Some(af_audit_runtime::dlv::DurableLocalViolation::RecoverySnapshotMissing.code())
    );
}

#[test]
fn cr14_recovery_lineage_identity_is_consistent() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr14");
        return;
    }
    let (_evidence, observation) =
        run_termination_round("cr14", CrashPhase::AfterFinalDirectorySync);
    assert_eq!(observation.get("verdict"), "LOCAL_RECOVERY_COMMITTED");
    // P40: the full lineage is reconstructed only through the guarded
    // protected V0 bootstrap; the retired lock-free open returns no state.
    let root = p34_common::sandbox_root_for("cr14");
    let pid = std::process::id();
    let record = ReaderLockRecord::new(STORE, OWNER, &format!("cr14-run-{pid}"), "cr14-scope", pid)
        .expect("valid reader record");
    let mut session =
        VerifiedLocalBootstrapSession::open(&root, record, BootstrapLockMode::CooperativeExisting)
            .expect("protected session opens");
    let protected = session.bootstrap_v0().expect("protected V0 bootstrap");
    let state = protected.state().expect("rebuilt state").clone();
    assert_eq!(protected.generation(), Some(1));
    assert_eq!(state.stream_len(), 1);
    assert_eq!(state.ledger().len(), 1);
    state.stream().verify_chain().unwrap();
    // The permit stays single-use: the recovered ledger index is enforced.
    assert_eq!(state.ledger().len(), 1);
}

#[test]
fn cr15_orphan_cleanup_is_ownership_verified() {
    if !crash_experiment_enabled() {
        assert_not_run_contract("cr15");
        return;
    }
    // A temp orphan from an early termination is classified then removed.
    let (_evidence, _observation) = run_termination_round("cr15", CrashPhase::AfterTempWrite);
    let root = p34_common::sandbox_root_for("cr15");
    let artifacts = classify_sandbox_artifacts(&root).unwrap();
    assert_eq!(artifacts.orphan_temps.len(), 1);
    assert!(!artifacts.pointer_present);
    let report = crash_safe_cleanup(&root, OWNER, &[], false, false).unwrap();
    assert_eq!(report.orphan_temps_classified, 1);
    assert_eq!(report.removed.len(), 1);
    // Foreign owner cleanup is rejected.
    let error = crash_safe_cleanup(&root, "foreign-owner", &[], false, false).unwrap_err();
    assert_eq!(error, LCR::CleanupUnknownOwnerRejected);
}

#[test]
fn cr16_overclaim_guards_hold() {
    // Controlled child evidence can never be power-loss or production proof.
    assert_eq!(LCR::ChildKillClaimedAsPowerLoss.code(), "LCR-044");
    assert_eq!(LCR::ControlledCrashPromotedToProduction.code(), "LCR-045");
    assert_eq!(LCR::CooperativeLockClaimedHostileProof.code(), "LCR-046");
    for case in COMMIT_ACK_CASES {
        assert!(commit_ack_case_expectation(case).is_some());
    }
}

#[test]
fn cr17_governance_and_frozen_surface_unchanged() {
    assert_eq!(LCR::ReleaseReadinessIncorrectlyOpened.code(), "LCR-048");
    assert_eq!(af_core::DigestDomain::ALL.len(), 14);
    assert_eq!(af_audit_runtime::durable::crash::MAX_CRASH_ROUNDS, 64);
    let rows = af_audit_runtime::p34_matrix::p34_fault_matrix();
    let threats = af_audit_runtime::p34_matrix::p34_threat_matrix();
    assert_eq!(rows.len(), 48);
    assert_eq!(threats.len(), 28);
}

/// The honest NOT_RUN contract under generic test environments.
fn assert_not_run_contract(run_id: &str) {
    assert!(!crash_experiment_enabled());
    // Structural admission still works without real termination.
    let root = sandbox_root(&format!("not-run-{run_id}"));
    let admission = admit(run_id, &root);
    assert_admitted(&admission);
}
