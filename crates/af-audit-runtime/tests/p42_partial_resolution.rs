//! P42 partial-genesis forward resolution tests
//! (AF-PHASE-P42-EXECUTION@1 §9, PG-01..PG-16).
//!
//! Only an already-durable genesis (pointer + generation-1 proof + matching
//! request) is safely resumable, and even then purely by idempotent replay.
//! Every lock-only, candidate-only, orphan, foreign, corrupted or unknown
//! state returns a non-resumable verdict and a fail-closed GHV diagnostic;
//! resolution never deletes, resets or fabricates state.

mod p42_common;

use af_audit_runtime::durable::genesis::{
    GenesisResolutionVerdict, classify_partial_resolution, forward_resume,
};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use p42_common::*;

#[test]
fn pg01_lock_established_no_candidate_requires_recovery() {
    let run = "pg01";
    let root = fresh_sandbox(run);
    plant_orphan_lock(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisPreparedRecoveryRequired
    );
    assert!(!resolution.permits_forward_resume);
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialResumeIdentityInsufficient)
    );
    assert_eq!(
        forward_resume(&root, &request(run)).unwrap_err().ghv(),
        Some(GHV::PartialResumeIdentityInsufficient)
    );
}

#[test]
fn pg02_owner_recorded_without_snapshot_requires_recovery() {
    let run = "pg02";
    let root = admitted_sandbox(run);
    plant_orphan_lock(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisPreparedRecoveryRequired
    );
    assert!(!resolution.permits_forward_resume);
}

#[test]
fn pg03_encoded_candidate_not_written_requires_recovery() {
    let run = "pg03";
    let root = fresh_sandbox(run);
    plant_orphan_lock(&root);
    plant_prepared_candidate(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisPreparedRecoveryRequired
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialResumeCandidateConflict)
    );
}

#[test]
fn pg04_partially_written_candidate_requires_recovery() {
    let run = "pg04";
    let root = fresh_sandbox(run);
    plant_orphan_lock(&root);
    plant_prepared_candidate(&root);
    assert!(
        !classify_partial_resolution(&root, &request(run))
            .unwrap()
            .permits_forward_resume
    );
}

#[test]
fn pg05_synced_candidate_without_pointer_requires_recovery() {
    let run = "pg05";
    let root = admitted_sandbox(run);
    plant_orphan_lock(&root);
    plant_prepared_candidate(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisPreparedRecoveryRequired
    );
    assert_eq!(
        forward_resume(&root, &request(run)).unwrap_err().ghv(),
        Some(GHV::PartialResumeCandidateConflict)
    );
}

#[test]
fn pg06_orphan_generation_without_pointer_is_history_unknown() {
    let run = "pg06";
    let root = fresh_sandbox(run);
    plant_orphan_generation(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisHistoryUnknown
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialHistoryUnknownRecoveryRequired)
    );
}

#[test]
fn pg07_pointer_candidate_in_tmp_is_not_resumable() {
    let run = "pg07";
    let root = admitted_sandbox(run);
    std::fs::create_dir_all(root.join(TMP_DIR)).unwrap();
    std::fs::write(root.join(TMP_DIR).join(POINTER), b"p42-store\n1\n").unwrap();
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert!(!resolution.permits_forward_resume);
    assert_ne!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisForwardResumeEligible
    );
}

#[test]
fn pg08_published_pointer_is_forward_resume_eligible() {
    let run = "pg08";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisForwardResumeEligible
    );
    assert!(resolution.permits_forward_resume);
}

#[test]
fn pg09_ack_lost_after_full_sync_resolves_by_replay() {
    let run = "pg09";
    let root = fresh_sandbox(run);
    let receipt = initialize(run, &root);
    // Model ACK uncertainty: durable data remains; the caller never saw the ACK.
    let query = forward_resume(&root, &request(run)).expect("safe replay resume");
    assert_eq!(query.verdict, "GENESIS_REPLAY_CONFIRMED");
    assert_eq!(query.receipt.genesis_identity(), receipt.genesis_identity());
}

#[test]
fn pg10_identical_request_retry_confirms_same_genesis() {
    let run = "pg10";
    let root = fresh_sandbox(run);
    let receipt = initialize(run, &root);
    let query = forward_resume(&root, &request(run)).unwrap();
    assert_eq!(query.receipt.genesis_identity(), receipt.genesis_identity());
    assert_eq!(query.receipt.generation(), 1);
}

#[test]
fn pg11_different_request_cannot_take_over_partial_genesis() {
    let run = "pg11";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let wrong = request_with_material(run, "hostile-material");
    let resolution = classify_partial_resolution(&root, &wrong).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisConflict
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialResumeDifferentRequest)
    );
    assert_eq!(
        forward_resume(&root, &wrong).unwrap_err().ghv(),
        Some(GHV::PartialResumeDifferentRequest)
    );
}

#[test]
fn pg12_corrupted_material_is_genesis_corrupted() {
    let run = "pg12";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    std::fs::write(root.join(GEN_DIR).join("gen-1.snap"), b"damaged").unwrap();
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisCorrupted
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialResumeMaterialCorrupted)
    );
    assert_eq!(
        forward_resume(&root, &request(run)).unwrap_err().ghv(),
        Some(GHV::PartialResumeMaterialCorrupted)
    );
}

#[test]
fn pg13_replaced_lock_object_blocks_resume() {
    let run = "pg13";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    let _ = std::fs::remove_file(root.join(LOCK_NAME));
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisConflict
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialResumeLockObjectReplaced)
    );
}

#[test]
fn pg14_foreign_owner_marker_conflict() {
    let run = "pg14";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    plant_foreign_owner(&root);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisConflict
    );
    assert_eq!(resolution.diagnostic, Some(GHV::PartialResumeWrongOwner));
    assert_eq!(
        forward_resume(&root, &request(run)).unwrap_err().ghv(),
        Some(GHV::PartialResumeWrongOwner)
    );
}

#[test]
fn pg15_unknown_external_file_is_history_unknown() {
    let run = "pg15";
    let root = fresh_sandbox(run);
    initialize(run, &root);
    plant_unknown_file(&root, "mystery.dat");
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisHistoryUnknown
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialHistoryUnknownRecoveryRequired)
    );
}

#[test]
fn pg16_empty_namespace_is_never_inferred_fresh_by_resolution() {
    let run = "pg16";
    let root = admitted_sandbox(run);
    let resolution = classify_partial_resolution(&root, &request(run)).unwrap();
    assert_eq!(
        resolution.verdict,
        GenesisResolutionVerdict::GenesisHistoryUnknown
    );
    assert_eq!(
        resolution.diagnostic,
        Some(GHV::PartialGenesisInferredFresh)
    );
    assert!(!resolution.permits_forward_resume);
}
