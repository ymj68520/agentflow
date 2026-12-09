//! P41 deterministic initialization fault injection (FI-01..FI-20,
//! AF-PHASE-P41-EXECUTION@1 §10). Every fault is a modeled, test-handle
//! failure (never real power loss): each fails closed with its injected GNV
//! code and leaves either a clean namespace (pre-material barriers) or an
//! explicitly partial, non-fresh namespace (post-material barriers).

mod p41_common;

use af_audit_runtime::durable::genesis::{
    GenesisFaultPoint, classify_genesis_state, initialize_store_genesis,
};
use p41_common::*;

#[test]
fn there_are_twenty_distinct_fault_barriers() {
    assert_eq!(GenesisFaultPoint::ALL.len(), 20);
    let unique: std::collections::BTreeSet<&str> =
        GenesisFaultPoint::ALL.iter().map(|f| f.as_str()).collect();
    assert_eq!(unique.len(), 20);
}

#[test]
fn every_fault_fails_closed_with_its_injected_diagnostic() {
    for (index, fault) in GenesisFaultPoint::ALL.iter().enumerate() {
        let root = admitted_sandbox(&format!("fi{index:02}"));
        let outcome = initialize_store_genesis(
            &root,
            &request(&format!("fi{index:02}")),
            writer_record("fi"),
            Some(*fault),
        );
        let error = outcome
            .result
            .as_ref()
            .expect_err("every injected fault must fail closed");
        assert_eq!(
            error.code(),
            fault.injected_code().code(),
            "fault {} must surface {}",
            fault.as_str(),
            fault.injected_code().code()
        );
        // No success ACK is ever returned under a fault.
        assert_ne!(outcome.reached_phase, "GENESIS_ACK_RETURNED");

        let pointer_present = root.join(POINTER).exists();
        match fault {
            // Barriers 17..=20 run after the pointer rename / final sync, so the
            // durable publication may be present even though the ACK is refused.
            GenesisFaultPoint::AfterPointerPublication
            | GenesisFaultPoint::BeforeFinalDirectorySync
            | GenesisFaultPoint::AfterSyncBeforeGenesisAck => {
                assert!(
                    pointer_present,
                    "{} leaves a durable pointer",
                    fault.as_str()
                );
            }
            // Every earlier barrier fails before the pointer is published.
            _ => assert!(
                !pointer_present,
                "{} must not publish a pointer",
                fault.as_str()
            ),
        }

        // From the lock-creation barrier onward (fault index >= 3 / barrier 4),
        // durable material exists and the namespace must never read as fresh.
        if index >= 3 {
            let state = classify_genesis_state(&root, OWNER).expect("post-fault classification");
            assert!(
                !state.permits_fresh_genesis(),
                "{} must leave a non-fresh, recovery-routed namespace",
                fault.as_str()
            );
        }
    }
}

#[test]
fn fault_after_sync_before_ack_is_recoverable_not_duplicated() {
    let root = admitted_sandbox("fi-ackunknown");
    let outcome = initialize_store_genesis(
        &root,
        &request("fi-ackunknown"),
        writer_record("fi"),
        Some(GenesisFaultPoint::AfterSyncBeforeGenesisAck),
    );
    assert!(outcome.result.is_err());
    // All durable material landed; replay returns the same genesis, no rebuild.
    let replay =
        af_audit_runtime::durable::genesis::replay_genesis(&root, &request("fi-ackunknown"))
            .expect("idempotent replay after ACK uncertainty");
    assert_eq!(replay.receipt.unwrap().generation(), 1);
}

#[test]
fn pre_material_faults_leave_a_clean_reusable_namespace() {
    for (index, fault) in [
        GenesisFaultPoint::BeforeSandboxAdmission,
        GenesisFaultPoint::AfterSandboxAdmission,
        GenesisFaultPoint::BeforeLockObjectCreation,
    ]
    .iter()
    .enumerate()
    {
        let root = admitted_sandbox(&format!("fi-clean{index}"));
        let outcome = initialize_store_genesis(
            &root,
            &request(&format!("fi-clean{index}")),
            writer_record("fi"),
            Some(*fault),
        );
        assert!(outcome.result.is_err());
        assert!(
            !root.join(LOCK_NAME).exists(),
            "no lock material before creation"
        );
        // A subsequent fault-free genesis on the clean namespace succeeds.
        let receipt = initialize(&format!("fi-clean{index}"), &root);
        assert_eq!(receipt.generation(), 1);
    }
}
