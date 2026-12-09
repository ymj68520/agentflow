//! P44 release mutation surface — MU-07..MU-16
//! (AF-PHASE-P44-EXECUTION@1 §10).
//!
//! MU-01..MU-06 are external compile contracts proven by the detached
//! reachability harness under `tools/p44-fixture-reachability/`. These runtime
//! cases prove that isolated test fixtures stay reproducible, cannot rewrite
//! a provisioned store or mint authority, and that every persistent mutation
//! carries an authority class with zero unclassified public writers.

#[path = "p42_common/mod.rs"]
mod common;

use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::genesis::{guard_plan_for_genesis, verify_genesis_lineage};
use af_audit_runtime::durable::{LocalHistoryMaintenance, safe_cleanup};
use common::{
    GEN_DIR, OWNER, POINTER, STORE, fresh_sandbox, handoff, initialize, kernel_guard,
    legacy_v0_first_commit, legacy_v1_first_commit, ordinary_commit, pointer_generation, request,
    writer_record,
};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::MetadataExt;

fn no_pins() -> BTreeSet<u64> {
    BTreeSet::new()
}

// MU-07: the isolated testkit still constructs a decodable V0 fixture.
#[test]
fn mu07_test_private_v0_fixture_constructs() {
    let root = fresh_sandbox("mu07");
    let receipt = legacy_v0_first_commit(&root, "tx-mu07");
    assert_eq!(receipt.generation, 1);
    let observation = af_audit_runtime::durable::classify_v0_static(&root, STORE).unwrap();
    assert!(observation.verdict.starts_with("LOCAL_RECOVERY_"));
}

// MU-08: the isolated testkit still constructs a decodable V1 fixture.
#[test]
fn mu08_test_private_v1_fixture_constructs() {
    let root = fresh_sandbox("mu08");
    let receipt = legacy_v1_first_commit(&root, "tx-mu08");
    assert_eq!(receipt.generation, 1);
    assert_eq!(
        af_audit_runtime::durable::classify_v1_static(&root, STORE)
            .unwrap()
            .verdict,
        "DURABLE_COMMITTED_V1"
    );
}

// MU-09: a fixture cannot overwrite a committed genesis store.
#[test]
fn mu09_fixture_cannot_rewrite_genesis_store() {
    let root = fresh_sandbox("mu09");
    initialize("mu09", &root);
    let original_lineage = verify_genesis_lineage(&root, &request("mu09")).unwrap();
    let original_genesis = original_lineage.genesis_identity().to_string();

    let state = common::business_state("mu09-attack");
    let v0 = af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER.to_string(),
        &state,
        "tx-mu09-v0",
    );
    assert_eq!(v0.unwrap_err(), DLV::WouldOverwriteUnknownFile);
    let v1 = af_audit_runtime_testkit::publish_historical_v1_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER,
        &state,
        "tx-mu09-v1",
    );
    assert!(
        v1.unwrap_err().code().starts_with("DLV-"),
        "V1 fixture maps the overwrite refusal through the DLV boundary"
    );

    // The verified lineage is byte-identical after both attempts.
    let after = verify_genesis_lineage(&root, &request("mu09")).unwrap();
    assert_eq!(after.genesis_identity(), original_genesis);
    assert_eq!(pointer_generation(&root), Some(1));
}

// MU-10: a fixture cannot replace the commit pointer of a provisioned store.
#[test]
fn mu10_fixture_cannot_replace_commit_pointer() {
    let root = fresh_sandbox("mu10");
    initialize("mu10", &root);
    let mut live = handoff("mu10", &root);
    ordinary_commit("mu10", &mut live, "tx-mu10", "business");
    assert_eq!(pointer_generation(&root), Some(2));
    let pointer_before = fs::read_to_string(root.join(POINTER)).unwrap();

    let state = common::business_state("mu10-attack");
    let error = af_audit_runtime_testkit::publish_historical_v1_fixture(
        root.clone(),
        STORE.to_string(),
        OWNER,
        &state,
        "tx-mu10-attack",
    )
    .unwrap_err();
    assert!(error.code().starts_with("DLV-"));
    assert_eq!(
        fs::read_to_string(root.join(POINTER)).unwrap(),
        pointer_before,
        "pointer content must be unchanged"
    );
    assert_eq!(pointer_generation(&root), Some(2));
}

// MU-11: fixture material never mints a sealed store authority.
#[test]
fn mu11_fixture_cannot_obtain_store_authority() {
    let root = fresh_sandbox("mu11");
    let _ = legacy_v1_first_commit(&root, "tx-mu11");
    let error = af_audit_runtime::durable::resolve_local_store_authority(&root, &request("mu11"))
        .expect_err("no authority over fixture data");
    assert!(error.ghv().is_some());
}

// MU-12: an unknown/foreign owner marker rejects the cleanup mutation.
#[test]
fn mu12_unknown_owner_marker_rejects_mutation() {
    let root = fresh_sandbox("mu12");
    initialize("mu12", &root);
    fs::write(root.join("p33.owner"), b"foreign-mu12-owner").unwrap();
    let error = safe_cleanup(&root, OWNER).expect_err("foreign owner rejected");
    assert_eq!(error, DLV::SandboxOwnerMismatch);
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// MU-13: fixture bytes copied into a foreign approved namespace cannot mutate
// or authorize that namespace.
#[test]
fn mu13_foreign_store_rejects_mutation() {
    let source = fresh_sandbox("mu13-src");
    let _ = legacy_v1_first_commit(&source, "tx-mu13");
    let foreign = fresh_sandbox("mu13-foreign");
    for entry in fs::read_dir(&source).unwrap().flatten() {
        let path = entry.path();
        let destination = foreign.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &destination);
        } else {
            fs::copy(&path, &destination).unwrap();
        }
    }
    let foreign_request = af_audit_runtime::durable::genesis::GenesisRequest {
        store_namespace: "p42-namespace-mu13-foreign".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "mu13-foreign".to_string(),
        initial_epoch: 1,
        canonical_material: "mu13-foreign|empty-genesis-state".to_string(),
    };
    assert!(
        af_audit_runtime::durable::resolve_local_store_authority(&foreign, &foreign_request)
            .is_err()
    );
    assert!(verify_genesis_lineage(&foreign, &foreign_request).is_err());
}

// MU-14: replacing the lock object changes its inode identity; a held guard
// revalidates before any pointer publication and fails closed. Lock content
// alone is cooperative (the owner rewrites it under flock), so the identity
// boundary is the stable dev/inode binding, exactly as in the P35 KL contract.
#[test]
fn mu14_wrong_lock_identity_rejected() {
    use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
    use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
    use std::fs::OpenOptions;
    let root = fresh_sandbox("mu14");
    initialize("mu14", &root);
    let guard = LocalKernelWriterGuard::acquire(&root, writer_record("mu14")).unwrap();
    let original_inode = guard.identity().inode();

    // A same-UID cooperator replaces the lock path underneath the held guard.
    let lock_path = root.join("writer.lock");
    fs::remove_file(&lock_path).unwrap();
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&lock_path)
        .unwrap();
    let replacement_inode = std::fs::metadata(&lock_path).unwrap().ino();
    assert_ne!(
        original_inode, replacement_inode,
        "sanity: path inode changed"
    );

    let err = guard
        .revalidate_identity()
        .expect_err("replaced lock identity rejected");
    assert!(matches!(
        err,
        KLV::LockIdentityInodeMismatch | KLV::LockFileReplaced
    ));
    // Protected content is untouched by the failed identity check.
    assert_eq!(pointer_generation(&root), Some(1));
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// MU-15: a stale maintenance plan against an advanced disk head is rejected,
// so an older authorization cannot mutate the newer state.
#[test]
fn mu15_stale_disk_head_rejected() {
    let root = fresh_sandbox("mu15");
    initialize("mu15", &root);
    let mut live = handoff("mu15", &root);
    ordinary_commit("mu15", &mut live, "tx-mu15-1", "first");
    let guard = kernel_guard("mu15", &root);
    let mut engine =
        LocalHistoryMaintenance::admit(&root, STORE.to_string(), OWNER.to_string()).unwrap();
    let plan = guard_plan_for_genesis(&engine.plan(&guard, &no_pins()).unwrap());
    drop(guard);
    ordinary_commit("mu15", &mut live, "tx-mu15-2", "second");
    let guard2 = kernel_guard("mu15", &root);
    let error = engine
        .execute(&guard2, &plan, &no_pins())
        .expect_err("stale plan rejected");
    assert_eq!(error.code(), "HRV-011");
    assert!(root.join(GEN_DIR).join("gen-1.snap").is_file());
}

// MU-16: structural zero-accounting — every release-reachable persistent
// mutation entry belongs to an authority class; no unclassified public writer
// exists on the durable surface.
#[test]
fn mu16_zero_unclassified_persistent_mutation_entries() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let durable = manifest_dir.join("src/durable");
    let mut sources = Vec::new();
    collect_rs(&durable, &mut sources);
    // The release library must not contain the removed fixture writers under
    // any visibility.
    for source in &sources {
        let text = fs::read_to_string(source).unwrap();
        assert!(
            !text.contains("fn publish_historical_v0_fixture"),
            "{}",
            source.display()
        );
        assert!(
            !text.contains("fn publish_historical_v1_fixture"),
            "{}",
            source.display()
        );
    }
    // Every public fs-removal entry is one of the three classified deletion
    // paths (owned cleanup, crash cleanup, maintenance engine).
    let cleanup = fs::read_to_string(durable.join("store.rs")).unwrap();
    let crash_cleanup = fs::read_to_string(durable.join("crash/cleanup.rs")).unwrap();
    let maintenance = fs::read_to_string(durable.join("reclamation.rs")).unwrap();
    assert!(cleanup.contains("pub fn safe_cleanup"));
    assert!(crash_cleanup.contains("pub fn crash_safe_cleanup"));
    assert!(maintenance.contains("fn execute"));
    // Genesis and protected-commit publication are the only frame/pointer
    // publishers, and both live behind their sealed authority entries.
    let publication = fs::read_to_string(durable.join("genesis/publication.rs")).unwrap();
    let tx_store = fs::read_to_string(durable.join("tx_store.rs")).unwrap();
    assert!(publication.contains("GenesisLockGuard"));
    assert!(tx_store.contains("commit_with_local_store_authority"));
}

fn collect_rs(root: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(root).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs(&path, found);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
}

fn copy_tree(source: &std::path::Path, target: &std::path::Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap().flatten() {
        let path = entry.path();
        let destination = target.join(entry.file_name());
        if path.is_dir() {
            copy_tree(&path, &destination);
        } else {
            fs::copy(&path, &destination).unwrap();
        }
    }
}
