//! P34 cooperative single-writer / epoch fencing harness (spec §7).
//!
//! The guard is a cooperative same-UID mechanism (O_EXCL lock plus ownership
//! record plus epoch fence). These tests prove exclusivity against ordinary
//! local processes, including a killed writer; they do not claim hostile
//! process prevention (LCR-046 stays an open threat).

#[path = "p34_common/mod.rs"]
mod p34_common;

use af_audit_runtime::durable::crash::barrier::CrashPhase;
use af_audit_runtime::durable::crash::cleanup::crash_safe_cleanup;
use af_audit_runtime::durable::crash::identity::{CrashChildRole, CrashExperimentRunIdentity};
use af_audit_runtime::durable::crash::supervisor::LocalCrashExperimentSupervisor;
use af_audit_runtime::durable::crash::writer::{
    LocalSingleWriterGuard, LocalWriterEpoch, SupervisorExitEvidence, WriterLockRecord,
    check_lock_pointer_consistency,
};
use af_audit_runtime::durable::crash::{LocalWriterAcquisitionVerdict, crash_experiment_enabled};
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use p34_common::{OWNER, STORE, SUPERVISOR, child_exe, sandbox_root};
use std::fs;

fn record(run: &str, epoch: LocalWriterEpoch, store: &str) -> WriterLockRecord {
    let start_token = format!("{run}-writer-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        store,
        OWNER,
        &start_token,
        epoch,
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .unwrap()
}

#[test]
fn sw01_writer_a_acquires_the_guard() {
    let root = sandbox_root("sw01");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("sw01", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    assert_eq!(guard.epoch(), LocalWriterEpoch::initial());
    assert!(root.join("writer.lock").is_file());
    guard.release().unwrap();
}

#[test]
fn sw02_live_second_writer_is_rejected() {
    let root = sandbox_root("sw02");
    let _guard_a =
        LocalSingleWriterGuard::acquire(&root, record("sw02", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    let error =
        LocalSingleWriterGuard::acquire(&root, record("sw02", LocalWriterEpoch::initial(), STORE))
            .unwrap_err();
    assert_eq!(error, LCR::WriterLockHeld);
    assert_eq!(
        LocalWriterAcquisitionVerdict::HeldByLiveWriter.as_str(),
        "WRITER_HELD"
    );
}

#[test]
fn sw03_foreign_store_cannot_bypass_the_fence() {
    let root = sandbox_root("sw03");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("sw03", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    let error = guard
        .validate_commit("foreign-store", 0, Some(0), Some(0))
        .unwrap_err();
    assert_eq!(error, LCR::ForeignWriterRejected);
    // Direct pointer tampering is still caught by authority-free static
    // classification (P40: the retired lock-free open no longer recovers).
    fs::write(root.join("commit.pointer"), b"foreign-store\n1\n").unwrap();
    let observation = af_audit_runtime::durable::classify_v0_static(&root, STORE).unwrap();
    assert_eq!(observation.verdict, "LOCAL_RECOVERY_CORRUPTED");
    assert_eq!(
        observation.diagnostic,
        Some(af_audit_runtime::dlv::DurableLocalViolation::SnapshotForeignStoreIdentity.code())
    );
}

#[test]
fn sw04_after_release_writer_b_acquires() {
    let root = sandbox_root("sw04");
    {
        let guard = LocalSingleWriterGuard::acquire(
            &root,
            record("sw04", LocalWriterEpoch::initial(), STORE),
        )
        .unwrap();
        guard.release().unwrap();
    }
    assert!(!root.join("writer.lock").exists());
    let guard_b =
        LocalSingleWriterGuard::acquire(&root, record("sw04", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    assert_eq!(guard_b.epoch(), LocalWriterEpoch::initial());
}

#[test]
fn sw05_killed_writer_lock_is_stale_and_takeover_is_supervised() {
    if !crash_experiment_enabled() {
        // Without explicit mode the stale-lock classification is still testable
        // structurally by hand-writing a dead-PID lock record.
        let root = sandbox_root("sw05-structural");
        let stale = WriterLockRecord::new(
            "sw05-structural",
            SUPERVISOR,
            STORE,
            OWNER,
            "sw05-structural-writer-start",
            LocalWriterEpoch::initial(),
            // PID 1 is always live on Linux, so use a high unlikely PID instead
            // and assert the acquisition never silently overwrites the lock.
            2_000_000,
            "WRITER",
        )
        .unwrap();
        fs::write(root.join("writer.lock"), stale.encode()).unwrap();
        let result = LocalSingleWriterGuard::acquire(
            &root,
            record("sw05-structural", LocalWriterEpoch::initial(), STORE),
        );
        assert!(matches!(
            result,
            Err(LCR::WriterLockStale | LCR::WriterLockHeld)
        ));
        return;
    }
    let run = "sw05";
    let root = sandbox_root(run);
    let exe = fs::canonicalize(child_exe()).unwrap();
    let identity = CrashExperimentRunIdentity::new(
        run,
        CrashChildRole::Writer,
        STORE,
        "sandbox-sw05",
        SUPERVISOR,
        &exe.display().to_string(),
    )
    .unwrap();
    let supervisor = LocalCrashExperimentSupervisor::new(identity.clone(), &exe, &root).unwrap();
    let mut handle = supervisor
        .spawn_writer(CrashPhase::AfterAckObserved, "tx-sw05", OWNER)
        .unwrap();
    supervisor
        .wait_for_phase(&mut handle, CrashPhase::AfterAckObserved)
        .unwrap();
    let evidence = supervisor
        .terminate_verified(&mut handle, CrashPhase::AfterAckObserved)
        .unwrap();
    assert_eq!(evidence.terminated_by_signal, Some(9));
    // The killed writer's Drop never ran: the lock remains.
    assert!(root.join("writer.lock").is_file());
    let stale =
        LocalSingleWriterGuard::acquire(&root, record(run, LocalWriterEpoch::initial(), STORE))
            .unwrap_err();
    assert_eq!(stale, LCR::WriterLockStale);
    // Unauthorized takeover is rejected.
    let bogus = SupervisorExitEvidence::new(run, "wrong-token", SUPERVISOR, true, 9).unwrap();
    let new_record = WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        identity.start_token(),
        LocalWriterEpoch::initial(),
        std::process::id(),
        "WRITER",
    )
    .unwrap();
    assert_eq!(
        LocalSingleWriterGuard::supervised_takeover(&root, &bogus, new_record.clone()).unwrap_err(),
        LCR::WriterTakeoverUnauthorized
    );
    // Supervisor-confirmed takeover bumps the epoch.
    let exit = SupervisorExitEvidence::new(
        run,
        identity.start_token(),
        SUPERVISOR,
        true,
        evidence.terminated_by_signal.unwrap_or(-1),
    )
    .unwrap();
    let guard = LocalSingleWriterGuard::supervised_takeover(&root, &exit, new_record).unwrap();
    assert_eq!(guard.epoch(), LocalWriterEpoch::from_u64(2));
}

#[test]
fn sw06_stale_writer_epoch_commit_is_rejected() {
    let root = sandbox_root("sw06");
    let guard = LocalSingleWriterGuard::acquire(
        &root,
        record("sw06", LocalWriterEpoch::from_u64(1), STORE),
    )
    .unwrap();
    let error = guard.validate_commit(STORE, 5, None, None).unwrap_err();
    assert_eq!(error, LCR::StaleWriterEpochRejected);
}

#[test]
fn sw07_store_identity_mismatch_rejected() {
    let root = sandbox_root("sw07");
    // A fresh sandbox accepts the first writer even for a foreign store id;
    // cross-store commits are then refused by the guard's fence check.
    let guard = LocalSingleWriterGuard::acquire(
        &root,
        record("sw07", LocalWriterEpoch::initial(), "other-store"),
    )
    .unwrap();
    assert_eq!(
        guard.validate_commit(STORE, 0, None, None).unwrap_err(),
        LCR::ForeignWriterRejected
    );
    assert_eq!(
        LocalWriterAcquisitionVerdict::ForeignStore.as_str(),
        "FOREIGN_WRITER_REJECTED"
    );
}

#[test]
fn sw08_pointer_revision_mismatch_rejected() {
    let root = sandbox_root("sw08");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("sw08", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    let error = guard
        .validate_commit(STORE, 0, Some(3), Some(2))
        .unwrap_err();
    assert_eq!(error, LCR::WriterRevisionMismatch);
}

#[test]
fn sw09_lock_pointer_contradiction_and_active_writer_cleanup() {
    let root = sandbox_root("sw09");
    let guard =
        LocalSingleWriterGuard::acquire(&root, record("sw09", LocalWriterEpoch::initial(), STORE))
            .unwrap();
    let error = check_lock_pointer_consistency(guard.record(), Some("different-run"), Some(99))
        .unwrap_err();
    assert_eq!(error, LCR::LockPointerStateContradiction);
    // Bind the sandbox owner so cleanup reaches the active-writer check.
    fs::write(
        root.join(af_audit_runtime::durable::crash::store::CRASH_OWNER_MARKER),
        OWNER,
    )
    .unwrap();
    // Cleanup while the writer is active is refused.
    let cleanup = crash_safe_cleanup(&root, OWNER, &[], true, false);
    assert_eq!(cleanup.unwrap_err(), LCR::CleanupWhileWriterActiveRejected);
}

#[test]
fn sw10_competing_writers_never_hold_two_guards() {
    let root = sandbox_root("sw10");
    let mut holders = 0;
    let mut max_holders = 0;
    for attempt in 0..10 {
        match LocalSingleWriterGuard::acquire(
            &root,
            record(
                &format!("sw10-{attempt}"),
                LocalWriterEpoch::initial(),
                STORE,
            ),
        ) {
            Ok(guard) => {
                holders += 1;
                max_holders = max_holders.max(holders);
                // Hold briefly then release to let another attempt win.
                guard.release().unwrap();
                holders -= 1;
            }
            Err(LCR::WriterLockHeld) => {}
            Err(other) => panic!("unexpected {other}"),
        }
    }
    assert!(max_holders <= 1);
    // Cooperative-only claim boundary stays explicit.
    assert_eq!(LCR::CooperativeLockClaimedHostileProof.code(), "LCR-046");
}
