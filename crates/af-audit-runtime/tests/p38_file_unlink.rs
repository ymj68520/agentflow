//! P38 open/unlink race validation (AF-PHASE-P38-EXECUTION@1 §9, FU-01..08),
//! migrated to the P43 authority plane.
//!
//! Genesis occupies the permanent retention root at generation 1; business
//! generations start at 2 and the first reclaimable generation is therefore
//! gen 2. A path removed before open is an explicit not-found; a protected
//! read blocks maintenance; an unlinked descriptor stays readable but never
//! becomes path reachability or current-head authority.

#[path = "p38_common/mod.rs"]
mod common;

use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use common::{STORE, authority, commit_distinct, genesis_store, read_session, run_gc, sandbox};
use std::fs;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt;

fn gen_path(root: &std::path::Path, generation: u64) -> std::path::PathBuf {
    root.join("generations")
        .join(format!("gen-{generation}.snap"))
}

// FU-01: a path removed before open is an explicit not-found, never a silent
// substitution of another generation.
#[test]
fn fu01_path_gone_before_open_is_explicit_not_found() {
    let root = sandbox("fu01");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu01", 3);
    run_gc(&root);
    assert!(!gen_path(&root, 2).exists());
    let mut session = read_session("fu01-reader", &root);
    let error = session.read_generation(2).expect_err("explicit not found");
    assert_eq!(error.code(), "RQV-022");
    let (handle, _) = session.read_current_head().unwrap();
    assert_eq!(handle.view().generation(), 4);
}

// FU-02: once a protected read starts, maintenance cannot unlink the file
// before the read completes because the shared lock covers the whole read.
#[test]
fn fu02_gc_cannot_enter_during_protected_read() {
    let root = sandbox("fu02");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu02", 3);
    let mut session = read_session("fu02-reader", &root);
    let (handle, receipt) = session.read_current_head().unwrap();
    assert_eq!(handle.view().generation(), 4);
    let verdict =
        af_audit_runtime::durable::classify_maintenance_access(&root, STORE, common::OWNER);
    assert_eq!(verdict.as_str(), "READER_ACTIVE");
    assert!(common::generation_exists(&root, 1));
    assert!(
        receipt
            .phases()
            .contains(&"AFTER_READ_COMPLETE".to_string())
    );
}

// FU-03: a held descriptor stays readable after unlink, but the path can no
// longer resolve the generation.
#[test]
fn fu03_path_reopen_after_unlink_fails() {
    let root = sandbox("fu03");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu03", 3);
    let target = gen_path(&root, 2);
    let held = fs::File::open(&target).unwrap();
    run_gc(&root);
    let mut still_readable = Vec::new();
    held.take(64).read_to_end(&mut still_readable).unwrap();
    assert!(!still_readable.is_empty());
    assert!(!target.exists());
    let mut session = read_session("fu03-reader", &root);
    let error = session.read_generation(2).expect_err("path cannot reopen");
    assert_eq!(error.code(), "RQV-022");
}

// FU-04: a recreated path with a new inode is not accepted as the generation.
#[test]
fn fu04_recreated_path_with_new_inode_fails_closed() {
    let root = sandbox("fu04");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu04", 2);
    let target = gen_path(&root, 2);
    let original_file = fs::File::open(&target).unwrap();
    let original_inode = original_file.metadata().unwrap().ino();
    fs::remove_file(&target).unwrap();
    fs::write(&target, b"not-a-snapshot").unwrap();
    let replacement_inode = fs::metadata(&target).unwrap().ino();
    assert_ne!(original_inode, replacement_inode);
    drop(original_file);
    let mut session = read_session("fu04-reader", &root);
    let error = session
        .read_generation(2)
        .expect_err("replacement rejected");
    assert_eq!(error.code(), "RQV-020");
}

// FU-05: a same-name generation replacement never decodes as the original.
#[test]
fn fu05_same_name_generation_replacement_rejected() {
    let root = sandbox("fu05");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu05", 2);
    let target = gen_path(&root, 2);
    let original = fs::read(&target).unwrap();
    let mut damaged = original.clone();
    damaged[8] ^= 0xAA;
    fs::write(&target, damaged).unwrap();
    let mut session = read_session("fu05-reader", &root);
    let error = session.read_generation(2).expect_err("damaged replacement");
    assert!(matches!(
        error,
        af_audit_runtime::durable::ReadSessionError::Rqv(
            RQV::ReadSessionSnapshotDecodeFailed | RQV::ReadSessionIndexIntegrityFailed
        )
    ));
}

// FU-06: bytes from an old descriptor are never the current authoritative head.
#[test]
fn fu06_old_fd_content_is_not_current_authority() {
    let root = sandbox("fu06");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu06", 2);
    let old_target = gen_path(&root, 2);
    let old_fd = fs::File::open(&old_target).unwrap();
    // Advance the authoritative head while the old descriptor stays open.
    {
        let g = common::writer_guard(&root, "fu06-advance", 1);
        let state = common::empty_state("fu06-material-3");
        store
            .commit_with_local_store_authority(
                &authority(&root),
                &g,
                &state,
                "tx-fu06-3",
                Some(3),
                1,
            )
            .unwrap();
    }
    let mut session = read_session("fu06-reader", &root);
    let (handle, receipt) = session.read_current_head().unwrap();
    assert_eq!(handle.view().generation(), 4);
    assert_eq!(receipt.generation(), 4);
    let mut old_bytes = Vec::new();
    old_fd.take(12).read_to_end(&mut old_bytes).unwrap();
    assert_eq!(&old_bytes[4..12], b"AFP36LS1");
    assert_ne!(receipt.generation(), 2);
}

// FU-07: an old descriptor cannot mint a current commit receipt.
#[test]
fn fu07_old_descriptor_cannot_mint_current_receipt() {
    let root = sandbox("fu07");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu07", 2);
    let old_target = gen_path(&root, 2);
    let raw_bytes = fs::read(&old_target).unwrap();
    run_gc(&root);
    assert_eq!(&raw_bytes[4..12], b"AFP36LS1");
    let mut session = read_session("fu07-reader", &root);
    let (_, receipt) = session.read_current_head().unwrap();
    // The only receipt available names the surviving head, never gen 2.
    assert_eq!(receipt.generation(), 3);
    let error = session
        .read_generation(2)
        .expect_err("no receipt for unlinked gen");
    assert_eq!(error.code(), "RQV-022");
}

// FU-08: after legal GC the store reopens cleanly and accepts new authorized
// commits.
#[test]
fn fu08_reopen_after_legal_gc_is_correct() {
    let root = sandbox("fu08");
    let mut store = genesis_store(&root);
    commit_distinct(&mut store, &root, "fu08", 3);
    run_gc(&root);
    let outcome = common::open_v1(&root);
    assert_eq!(
        outcome.verdict,
        af_audit_runtime::durable::DurableRecoveryVerdict::CommittedV1
    );
    assert_eq!(outcome.generation, Some(4));
    let g = common::writer_guard(&root, "fu08-new", 1);
    let state = common::empty_state("fu08-material-4");
    let receipt = store
        .commit_with_local_store_authority(&authority(&root), &g, &state, "tx-fu08-4", Some(4), 1)
        .unwrap();
    assert_eq!(receipt.generation, 5);
}
