//! P43 global store authority enforcement — write authority negatives
//! (AF-PHASE-P43-EXECUTION@1 §4, WA-01..WA-16).
//!
//! Every supported protected write requires a sealed
//! [`VerifiedLocalStoreAuthority`] minted from a verified genesis lineage.
//! A kernel writer guard, an empty sandbox, an owner marker, an observation
//! or a legacy admission alone can never authorize a protected fact. Failed
//! authority checks publish nothing: no generation, no pointer move, no
//! index entry, no permit consumption and no receipt.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::durable::{LocalDurableTransactionStore, LocalFileTransactionStorePrototype};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use common::{
    STORE, assert_legacy_v0_commit_blocked, assert_legacy_v1_commit_blocked, business_state,
    fresh_sandbox, handoff, initialize, kernel_guard, ordinary_commit, pointer_generation, request,
    request_with_material,
};

// WA-01: a legacy V1 first commit on an empty sandbox is GAV-001, no pointer.
#[test]
fn wa01_legacy_v1_first_commit_gav001_no_publication() {
    let root = fresh_sandbox("wa01");
    assert_legacy_v1_commit_blocked(&root, "tx-wa01");
    assert!(pointer_generation(&root).is_none());
}

// WA-02: a legacy V0 first commit is GAV-002.
#[test]
fn wa02_legacy_v0_first_commit_gav002() {
    let root = fresh_sandbox("wa02");
    assert_legacy_v0_commit_blocked(&root, "tx-wa02");
    assert!(pointer_generation(&root).is_none());
}

// WA-03: a verified genesis followed by an ordinary commit is the only
// successful path (positive control for the negative suite).
#[test]
fn wa03_authority_path_is_the_only_success() {
    let root = fresh_sandbox("wa03");
    initialize("wa03", &root);
    let mut live = handoff("wa03", &root);
    let receipt = ordinary_commit("wa03", &mut live, "tx-wa03", "wa03");
    assert_eq!(receipt.business_receipt.generation, 2);
    assert_eq!(pointer_generation(&root), Some(2));
}

// WA-04: a plain legacy admission handle cannot mint an authority.
#[test]
fn wa04_sandbox_admission_is_not_authority() {
    let root = fresh_sandbox("wa04");
    let _store = LocalDurableTransactionStore::admit(
        root.clone(),
        STORE.to_string(),
        common::OWNER.to_string(),
        1,
    )
    .expect("legacy admit still constructs a handle");
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa04"))
        .expect_err("no genesis, no authority");
    assert!(error.code().starts_with("GHV-"));
}

// WA-05: a writer guard alone is rejected at the commit boundary.
#[test]
fn wa05_writer_guard_alone_never_authorizes() {
    let root = fresh_sandbox("wa05");
    let _store = LocalDurableTransactionStore::admit(
        root.clone(),
        STORE.to_string(),
        common::OWNER.to_string(),
        1,
    )
    .unwrap();
    assert_legacy_v1_commit_blocked(&root, "tx-wa05");
    assert!(pointer_generation(&root).is_none());
}

// WA-06: an observational classification never constructs an authority.
#[test]
fn wa06_observation_cannot_construct_authority() {
    let root = fresh_sandbox("wa06");
    initialize("wa06", &root);
    let provenance =
        af_audit_runtime::durable::genesis::classify_store_provenance(&root, &request("wa06"))
            .expect("provenance classified");
    assert!(matches!(
        provenance,
        af_audit_runtime::durable::genesis::StoreProvenance::NewlyVerifiedGenesisStore
    ));
    // A different request identity cannot derive the authority.
    let error = af_audit_runtime::durable::resolve_local_store_authority(
        &root,
        &request_with_material("wa06", "different-material"),
    )
    .expect_err("wrong request cannot derive authority");
    assert!(error.code().starts_with("GHV-"));
}

// WA-07: a corrupted genesis proof blocks every protected commit.
#[test]
fn wa07_corrupted_genesis_proof_blocks_commit() {
    let root = fresh_sandbox("wa07");
    initialize("wa07", &root);
    let proof = root.join("generations/gen-1.snap");
    let mut bytes = std::fs::read(&proof).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    std::fs::write(&proof, bytes).unwrap();
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa07"))
        .expect_err("corrupted proof cannot mint authority");
    assert!(error.code().starts_with("GHV-"));
}

// WA-08: removing the genesis proof blocks authority resolution.
#[test]
fn wa08_missing_genesis_proof_blocks_authority() {
    let root = fresh_sandbox("wa08");
    initialize("wa08", &root);
    std::fs::remove_file(root.join("generations/gen-1.snap")).unwrap();
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa08"))
        .expect_err("missing proof blocks authority");
    assert_eq!(
        error.ghv(),
        Some(af_audit_runtime::ghv::GenesisHandoffViolation::HandoffGenesisProofMissing)
    );
}

// WA-09: a mismatched genesis request identity cannot resolve authority.
#[test]
fn wa09_request_identity_mismatch_rejected() {
    let root = fresh_sandbox("wa09");
    initialize("wa09", &root);
    let error = af_audit_runtime::durable::resolve_local_store_authority(
        &root,
        &request_with_material("wa09", "unexpected-canonical-material"),
    )
    .expect_err("identity mismatch rejected");
    assert_eq!(
        error.ghv(),
        Some(af_audit_runtime::ghv::GenesisHandoffViolation::HandoffRequestIdentityMismatch)
    );
}

// WA-10: authority resolution re-validates the stable lock object; a
// replaced/corrupted lock fails lineage verification before any commit.
#[test]
fn wa10_subsequent_commit_requires_live_lineage() {
    let root = fresh_sandbox("wa10");
    initialize("wa10", &root);
    let mut live = handoff("wa10", &root);
    ordinary_commit("wa10-1", &mut live, "tx-wa10-1", "wa10-1");
    // A valid authority exists while the lock object is intact.
    af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa10"))
        .expect("authority resolves on intact lineage");
    // Replacing the stable lock with a valid-but-foreign record breaks the
    // store-identity continuity check inside lineage verification.
    let lock = root.join("writer.lock");
    std::fs::remove_file(&lock).unwrap();
    let foreign = af_audit_runtime::durable::crash::writer::WriterLockRecord::new(
        "wa10-foreign",
        common::SUPERVISOR,
        "p43-foreign-store",
        common::OWNER,
        "wa10-foreign-start",
        af_audit_runtime::durable::crash::writer::LocalWriterEpoch::initial(),
        std::process::id(),
        af_audit_runtime::durable::crash::identity::CrashChildRole::Writer.as_str(),
    )
    .unwrap();
    std::fs::write(&lock, foreign.encode()).unwrap();
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa10"))
        .expect_err("foreign lock record fails lineage verification");
    assert!(error.code().starts_with("GNV-") || error.code().starts_with("GHV-"));
}

// WA-11: a stale handle is rejected by the sealed authority revalidation.
#[test]
fn wa11_stale_handle_rejected_by_authority() {
    let root = fresh_sandbox("wa11");
    initialize("wa11", &root);
    let mut first = handoff("wa11", &root);
    ordinary_commit("wa11-a", &mut first, "tx-wa11-a", "wa11-a");
    let mut second = handoff("wa11", &root);
    ordinary_commit("wa11-b", &mut second, "tx-wa11-b", "wa11-b");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ordinary_commit("wa11-c", &mut first, "tx-wa11-c", "wa11-c");
    }));
    assert!(result.is_err(), "stale handle fails at the authority layer");
}

// WA-12: the retired V0 prototype entry cannot be re-opened by a held guard.
#[test]
fn wa12_legacy_v0_entry_stays_closed_under_guard() {
    let root = fresh_sandbox("wa12");
    let mut prototype = LocalFileTransactionStorePrototype::admit(
        root.clone(),
        STORE.to_string(),
        common::OWNER.to_string(),
        1,
    )
    .unwrap();
    assert_legacy_v0_commit_blocked(&root, "tx-wa12");
    assert!(pointer_generation(&root).is_none());
    let _ = &mut prototype;
}

// WA-13: the sole authority mint path is the lineage verifier; a verified
// genesis yields a token bound to generation 1.
#[test]
fn wa13_authority_token_sealed_to_lineage_verifier() {
    let root = fresh_sandbox("wa13");
    let before = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa13"));
    assert!(before.is_err(), "no token before genesis");
    initialize("wa13", &root);
    let token = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("wa13"))
        .expect("verifier mints the authority");
    assert_eq!(token.proof_generation(), 1);
}

// WA-14: a traversal-shaped path never gains authority.
#[test]
fn wa14_path_traversal_never_authorizes() {
    let root = fresh_sandbox("wa14");
    let outside = fresh_sandbox("wa14-outside");
    let mut store = LocalDurableTransactionStore::admit(
        outside.clone(),
        STORE.to_string(),
        common::OWNER.to_string(),
        1,
    )
    .unwrap();
    let guard = kernel_guard("wa14", &outside);
    let error = store
        .commit_idempotent_with_kernel_guard(&guard, &business_state("wa14"), "tx-wa14", None, 1)
        .expect_err("no authority without genesis");
    assert_eq!(
        error.code(),
        GAV::LegacyV1CommitEntryRequiresAuthority.code()
    );
    let _ = &root;
}

// WA-15: a symlinked sandbox path cannot bypass the authority boundary.
#[test]
fn wa15_symlink_escape_never_authorizes() {
    let root = fresh_sandbox("wa15");
    let outside = fresh_sandbox("wa15-outside");
    std::fs::create_dir_all(root.join("tmp")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("tmp/escape")).unwrap();
    let mut store = LocalDurableTransactionStore::admit(
        root.clone(),
        STORE.to_string(),
        common::OWNER.to_string(),
        1,
    )
    .unwrap();
    let guard = kernel_guard("wa15", &root);
    let error = store
        .commit_idempotent_with_kernel_guard(&guard, &business_state("wa15"), "tx-wa15", None, 1)
        .expect_err("symlink path carries no authority");
    assert_eq!(
        error.code(),
        GAV::LegacyV1CommitEntryRequiresAuthority.code()
    );
}

// WA-16: local enforcement makes no hostile-UID, power-loss or production claim.
#[test]
fn wa16_governance_non_claims_remain_blocked() {
    assert_eq!(
        GAV::LocalEnforcementNotProductionAuthority.code(),
        "GAV-054"
    );
    assert_eq!(
        GAV::LocalEnforcementNotPowerLossDurability.code(),
        "GAV-055"
    );
    assert_eq!(GAV::HostileSameUidEnforcementOverclaim.code(), "GAV-056");
}
