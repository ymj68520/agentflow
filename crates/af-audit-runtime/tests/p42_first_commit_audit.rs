//! P42 global first-protected-commit reachability audit and the executable
//! GAP-P42-01..08 counterexamples (AF-PHASE-P42-EXECUTION@1 §4).
//!
//! The legacy `admit` paths are confirmed reachable for a first protected
//! commit on a fresh sandbox, but their output is confined to the legacy plane:
//! it carries no genesis binding and cannot obtain a sealed handoff. The
//! genesis-plane first commit exists only through `VerifiedGenesisHandoff`.

mod p42_common;

use af_audit_runtime::durable::genesis::{classify_store_provenance, verify_genesis_handoff};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use p42_common::*;

#[test]
fn gap01_legacy_v1_admit_reaches_first_commit_without_genesis() {
    let run = "gap01";
    let root = admitted_sandbox(run);
    // P43 closure: the legacy guarded commit fails closed with GAV-001.
    assert_legacy_v1_commit_blocked(&root, "gap01-tx");
    assert_eq!(pointer_generation(&root), None);
    // A historical legacy V1 head can exist only through the TEST_ONLY
    // fixture constructor, never through a supported commit entry.
    let receipt = legacy_v1_first_commit(&root, "gap01-tx");
    assert_eq!(receipt.generation, 1);
    assert_eq!(pointer_generation(&root), Some(1));

    // Disposition: the store is a valid legacy store, not a verified genesis,
    // and a handoff cannot be minted from it (no matching GenesisRequest).
    let provenance =
        classify_store_provenance(&root, &request(run)).expect("provenance classified");
    assert_ne!(provenance.as_str(), "NEWLY_VERIFIED_GENESIS_STORE");
    let error = verify_genesis_handoff(&root, &request(run)).expect_err("no genesis handoff");
    assert_eq!(error.ghv(), Some(GHV::HandoffRequestIdentityMismatch));
}

#[test]
fn gap02_legacy_v0_admit_reaches_first_commit_without_genesis() {
    let run = "gap02";
    let root = admitted_sandbox(run);
    // P43 closure: the legacy V0 guarded commit fails closed with GAV-002.
    assert_legacy_v0_commit_blocked(&root, "gap02-tx");
    assert_eq!(pointer_generation(&root), None);
    // Historical V0 data can only be planted through the fixture constructor.
    let receipt = legacy_v0_first_commit(&root, "gap02-tx");
    assert_eq!(receipt.generation, 1);
    assert_eq!(pointer_generation(&root), Some(1));

    // A V0 head cannot even decode as a V1 genesis proof.
    let error = verify_genesis_handoff(&root, &request(run)).expect_err("v0 cannot hand off");
    assert!(matches!(
        error.ghv(),
        Some(GHV::HandoffGenesisProofNotV1 | GHV::HandoffRequestIdentityMismatch)
    ));
}

#[test]
fn gap03_writer_guard_creates_lock_for_identity_incomplete_store() {
    let run = "gap03";
    let root = admitted_sandbox(run);
    assert!(!root.join(LOCK_NAME).exists());
    // The P35 guard opens create(true), so it can establish a lock object even
    // though no genesis authority exists yet (documented structural gap).
    let guard = LocalKernelWriterGuard::acquire(&root, writer_record(run)).expect("guard acquired");
    assert!(root.join(LOCK_NAME).exists());
    drop(guard);

    // Closure: that lock alone never becomes genesis authority; handoff still
    // fails because there is no generation-1 genesis proof.
    let error = verify_genesis_handoff(&root, &request(run)).expect_err("lock is not genesis");
    assert!(error.ghv().is_some());
}

#[test]
fn gap04_genesis_store_can_be_taken_over_by_transaction_runtime() {
    let run = "gap04";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    // The P41 gap "completed genesis cannot enter the normal runtime" is
    // closed: a live store handle is constructed through the sealed handoff.
    let handoff = handoff(run, &root);
    assert_eq!(handoff.live_store().generation(), 1);
    assert_eq!(handoff.head_generation(), 1);
}

#[test]
fn gap05_handoff_preserves_store_and_genesis_identity() {
    let run = "gap05";
    let root = fresh_sandbox(run);
    let genesis = initialize(run, &root);
    let handoff = handoff(run, &root);
    assert_eq!(handoff.store_identity(), genesis.store_identity());
    assert_eq!(handoff.genesis_identity(), genesis.genesis_identity());
    assert_eq!(handoff.lock_inode(), genesis.lock_inode());
}

#[test]
fn gap06_generation_one_deletion_would_break_genesis_and_is_blocked() {
    let run = "gap06";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    // The retention guard refuses unlink of the unique proof.
    let blocked =
        af_audit_runtime::durable::genesis::assert_genesis_unlink_safe("generations/gen-1.snap")
            .expect_err("genesis unlink blocked");
    assert_eq!(blocked.ghv(), Some(GHV::GenesisUnlinkDoubleCheckFailed));
}

#[test]
fn gap07_partial_genesis_has_a_safe_classification_boundary() {
    let run = "gap07";
    let root = fresh_sandbox(run);
    plant_orphan_lock(&root);
    let resolution =
        af_audit_runtime::durable::genesis::classify_partial_resolution(&root, &request(run))
            .unwrap();
    assert!(!resolution.permits_forward_resume);
    assert!(resolution.diagnostic.is_some());
}

#[test]
fn gap08_genesis_receipt_is_not_mapped_to_business_commit_receipt() {
    let run = "gap08";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let mut handoff = handoff(run, &root);
    let business = ordinary_commit(run, &mut handoff, "gap08-tx", "business");

    // The two receipt domains are distinct types with distinct identity slots:
    // genesis stays at generation 1, the business receipt advances to 2.
    let genesis_query =
        af_audit_runtime::durable::genesis::replay_genesis_lineage(&root, &request(run)).unwrap();
    assert_eq!(genesis_query.receipt.generation(), 1);
    assert_eq!(business.business_receipt.generation, 2);
    assert_ne!(
        genesis_query.receipt.genesis_identity(),
        business.business_receipt.transaction_identity
    );
}
