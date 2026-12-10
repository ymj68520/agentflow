#![cfg(windows)]
// Windows-only acceptance cases: they invoke the operating system's own `icacls` and
// `mklink`, so the whole file compiles away on unix. The unix contract has its own
// target, `af_platform_posix_private_material`.
//! AR-02A acceptance target: private file and directory protection, verified by the
//! product.
//!
//! Every case runs inside a synthetic directory this account owns under the process temp
//! directory. No real user secret is read, no cross-account access is attempted, and no
//! directory outside the sandbox is re-permissioned.
//!
//! The cases deliberately go after the three things an access-control claim can get wrong:
//!
//! * it can *install* a rule and never read it back — covered by the read-back cases;
//! * it can *accept* an object whose rule is weaker than declared — covered by the
//!   loosened-DACL and inherited-rule cases;
//! * it can *fail open* — covered by the cases that require the object to be absent, or
//!   the rule to be unchanged, after a refusal.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use af_platform_win::{
    GrantRole, ObjectKind, PrivateFile, PrivateMaterialError, backend_id, contract_id,
    create_private_dir_all, ensure_private_dir_all, harden_private_dir, verify_private_dir,
    verify_private_file,
};

static SANDBOX_COUNTER: AtomicU32 = AtomicU32::new(0);

/// A synthetic directory owned by this account, removed on drop.
struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let unique = SANDBOX_COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "af-platform-win-{:08x}-{unique:04}-{label}",
            std::process::id()
        ));
        // A leftover from an interrupted run must not be reused, because the cases below
        // depend on knowing whether an object existed before the call.
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("sandbox root");
        Self { root }
    }

    fn path(&self, leaf: &str) -> PathBuf {
        self.root.join(leaf)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn current_user_sid(report: &af_platform_win::Report) -> String {
    report
        .grants()
        .iter()
        .find(|grant| grant.role() == GrantRole::CurrentUser)
        .map(|grant| grant.principal().to_string())
        .expect("a report must name the current user")
}

fn role_for(report: &af_platform_win::Report, role: GrantRole) -> Option<String> {
    report
        .grants()
        .iter()
        .find(|grant| grant.role() == role)
        .map(|grant| grant.principal().to_string())
}

// ---------------------------------------------------------------------------------------
// The contract identity itself is asserted, so an evidence document cannot cite a rule that
// this build does not enforce.
// ---------------------------------------------------------------------------------------

#[test]
fn the_contract_identity_is_pinned() {
    assert_eq!(contract_id(), "af-private-material/1:windows_dacl:current_user+system+administrators");
    assert_eq!(backend_id(), "windows_dacl");
}

#[test]
fn a_private_file_is_created_with_the_declared_rule() {
    let sandbox = Sandbox::new("file-create");
    let target = sandbox.path("supervision.key");

    let report = {
        let mut file = PrivateFile::create(&target).expect("create private file");
        file.write_all(b"secret-material").expect("write");
        file.sync_all().expect("sync");
        file.report().clone()
    };

    assert_eq!(report.kind(), ObjectKind::File);
    assert_eq!(report.contract_id(), contract_id());
    // The creation-time report is a snapshot taken before the caller writes anything, so
    // its size is zero by construction. The size after writing is proven by re-verifying.
    assert_eq!(report.bytes(), 0, "a freshly created file is empty when verified");
    assert!(
        report.inheritance_protected(),
        "a created private file must carry SE_DACL_PROTECTED"
    );

    let principals = report.principal_list();
    assert_eq!(principals.len(), 3, "exactly three principals, observed {principals:?}");
    assert!(
        principals.contains(&role_for(&report, GrantRole::System).expect("system grant")),
        "SYSTEM must be admitted for operating-system maintenance"
    );
    assert!(
        principals.contains(&role_for(&report, GrantRole::Administrators).expect("admins grant")),
        "BUILTIN\\Administrators must be admitted for recovery of the operator's own data"
    );
    assert!(
        principals.contains(&current_user_sid(&report)),
        "the current user must be admitted"
    );
    assert!(
        !principals.iter().any(|principal| principal == "S-1-1-0"),
        "Everyone must never appear"
    );
    assert!(
        !principals.iter().any(|principal| principal == "S-1-5-11"),
        "Authenticated Users must never appear"
    );
    assert!(
        !principals.iter().any(|principal| principal == "S-1-5-32-545"),
        "BUILTIN\\Users must never appear"
    );

    let mut observed = String::new();
    std::io::Read::read_to_string(
        &mut std::fs::File::open(&target).expect("reopen"),
        &mut observed,
    )
    .expect("read back");
    assert_eq!(observed, "secret-material");

    let after = verify_private_file(&target, 4096).expect("reverify after writing");
    assert_eq!(after.bytes(), 15, "the reverified report must carry the real size");
    assert_eq!(after.principal_list(), report.principal_list());
}

#[test]
fn a_private_directory_is_created_with_an_inheritable_rule() {
    let sandbox = Sandbox::new("dir-create");
    let target = sandbox.path("host");

    let directory = create_private_dir_all(&target).expect("create private dir");
    let report = directory.report().clone();

    assert_eq!(report.kind(), ObjectKind::Directory);
    assert!(report.inheritance_protected());
    assert_eq!(report.principal_list().len(), 3);
    assert!(
        report.grants().iter().all(af_platform_win::Grant::inheritable),
        "every grant on a private directory must be inheritable so children carry it"
    );
    assert!(target.is_dir());
}

#[test]
fn a_child_of_a_private_directory_inherits_exactly_the_declared_principals() {
    let sandbox = Sandbox::new("dir-inherit");
    let target = sandbox.path("host");
    let parent = create_private_dir_all(&target).expect("create private dir");

    // A plain child created by the standard library, not by this crate: this is the only
    // way to observe what the directory actually propagates.
    let child = target.join("plain-child.json");
    std::fs::write(&child, b"{}").expect("write plain child");

    let error = verify_private_file(&child, 4096)
        .expect_err("a merely inherited rule must not be accepted as product-private");
    match &error {
        PrivateMaterialError::NotPrivate {
            offending,
            observed,
            ..
        } => {
            assert_eq!(error.kind(), "not_private");
            assert!(
                offending.iter().any(|entry| entry.contains("inherited")),
                "the refusal must say that the rule is merely inherited, got {offending:?}"
            );
            for principal in parent.report().principal_list() {
                assert!(
                    observed.contains(&principal),
                    "the propagated rule must carry {principal}; observed {observed}"
                );
            }
            assert!(!observed.contains("S-1-1-0"), "Everyone must not be propagated");
            assert!(
                !observed.contains("S-1-5-11"),
                "Authenticated Users must not be propagated"
            );
            assert!(
                !observed.contains("S-1-5-32-545"),
                "BUILTIN\\Users must not be propagated"
            );
        }
        other => panic!("expected a typed not-private refusal, got {other:?}"),
    }
}

#[test]
fn an_existing_protected_file_reopens_and_verifies_to_the_same_rule() {
    let sandbox = Sandbox::new("file-reopen");
    let target = sandbox.path("host-state.json");

    let created = {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(b"{\"generation\":7}").expect("write");
        file.sync_all().expect("sync");
        file.report().clone()
    };
    let reopened = verify_private_file(&target, 4096).expect("reopen and verify");

    assert_eq!(reopened.principal_list(), created.principal_list());
    assert_eq!(reopened.owner(), created.owner());
    assert_eq!(created.bytes(), 0, "the creation snapshot was taken before the write");
    assert_eq!(reopened.bytes(), 16, "the reopened report sees the written bytes");
    assert!(reopened.inheritance_protected());
}

#[test]
fn an_unprotected_existing_object_is_refused_and_its_rule_is_unchanged() {
    let sandbox = Sandbox::new("dir-unprotected");
    let target = sandbox.path("existing");
    std::fs::create_dir(&target).expect("plain mkdir");
    let profile_before = describe_raw(&target);

    let error = ensure_private_dir_all(&target)
        .expect_err("an existing directory whose rule is not the declared one must be refused");
    assert_eq!(error.kind(), "not_private");
    assert_eq!(
        describe_raw(&target),
        profile_before,
        "a refusal must not change the object's rule"
    );

    // The explicit gate is the only way to adopt it, and afterwards it verifies.
    let hardened = harden_private_dir(&target).expect("harden");
    assert_eq!(hardened.principal_list().len(), 3);
    assert!(hardened.inheritance_protected());
    let reverified = verify_private_dir(&target).expect("verify after harden");
    assert_eq!(reverified.principal_list(), hardened.principal_list());
}

#[test]
fn a_loosened_dacl_is_refused_and_the_offending_principal_is_named() {
    let sandbox = Sandbox::new("file-loosened");
    let target = sandbox.path("receipt.json");
    {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(b"{}").expect("write");
    }

    // Grant Everyone read access with the operating system's own ACL tool. This changes
    // only a synthetic file this account created.
    let status = std::process::Command::new("icacls")
        .arg(&target)
        .arg("/grant")
        .arg("*S-1-1-0:(R)")
        .status()
        .expect("run icacls");
    assert!(status.success(), "icacls must be able to loosen the synthetic file");

    let error = verify_private_file(&target, 4096)
        .expect_err("a file that now grants Everyone must be refused");
    assert_eq!(error.kind(), "not_private");
    assert!(
        error.is_disclosure_risk(),
        "a widened rule is a possible disclosure, not an environmental failure"
    );
    match &error {
        PrivateMaterialError::NotPrivate { offending, .. } => assert!(
            offending.iter().any(|entry| entry.starts_with("S-1-1-0")),
            "the offending principal must be named by SID, got {offending:?}"
        ),
        other => panic!("expected not-private, got {other:?}"),
    }
}

#[test]
fn a_directory_is_not_accepted_as_a_file_and_a_file_is_not_accepted_as_a_directory() {
    let sandbox = Sandbox::new("wrong-kind");
    let directory = create_private_dir_all(&sandbox.path("host")).expect("dir");
    let file = sandbox.path("state.json");
    {
        let mut handle = PrivateFile::create(&file).expect("file");
        handle.write_all(b"x").expect("write");
    }

    let as_file = verify_private_file(directory.path(), 4096).expect_err("directory as file");
    assert_eq!(as_file.kind(), "unsupported_object");
    let as_directory = verify_private_dir(&file).expect_err("file as directory");
    assert_eq!(as_directory.kind(), "unsupported_object");
}

#[test]
fn an_already_existing_object_is_never_adopted_by_creation() {
    let sandbox = Sandbox::new("already-exists");
    let file = sandbox.path("existing.json");
    std::fs::write(&file, b"{}").expect("plain write");
    let file_error = PrivateFile::create(&file).expect_err("existing file");
    assert_eq!(file_error.kind(), "already_exists");

    let directory = sandbox.path("existing-dir");
    std::fs::create_dir(&directory).expect("plain mkdir");
    let directory_error = create_private_dir_all(&directory).expect_err("existing dir");
    assert_eq!(directory_error.kind(), "already_exists");
}

#[test]
fn a_failed_creation_leaves_no_object_behind() {
    let sandbox = Sandbox::new("missing-parent");
    let target = sandbox.path("absent-parent/secret.key");

    let error = PrivateFile::create(&target).expect_err("missing parent must fail closed");
    assert_eq!(error.kind(), "platform", "got {error}");
    assert!(
        !target.exists(),
        "a refused creation must not leave an object behind"
    );
    assert!(
        error.to_string().contains("Win32 error"),
        "the error must carry the Win32 code: {error}"
    );
}

#[test]
fn an_oversized_file_is_refused_before_it_is_read() {
    let sandbox = Sandbox::new("oversize");
    let target = sandbox.path("big.json");
    {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(&vec![b'a'; 128]).expect("write");
    }
    let error = verify_private_file(&target, 64).expect_err("oversized");
    assert_eq!(error.kind(), "size_exceeded");
    assert!(!error.is_disclosure_risk());
}

#[test]
fn a_reparse_point_target_is_refused_rather_than_followed() {
    let sandbox = Sandbox::new("junction-target");
    let real = sandbox.path("real");
    create_private_dir_all(&real).expect("real dir");
    let link = sandbox.path("link");
    make_directory_junction(&link, &real);

    let error = verify_private_dir(&link).expect_err("a junction must be refused");
    assert_eq!(error.kind(), "unsupported_object");
    assert!(
        error.to_string().contains("reparse point"),
        "the refusal must name the reason: {error}"
    );
}

#[test]
fn an_ancestor_reparse_point_is_refused_before_creation() {
    let sandbox = Sandbox::new("junction-ancestor");
    let real = sandbox.path("real");
    std::fs::create_dir(&real).expect("real dir");
    let link = sandbox.path("link");
    make_directory_junction(&link, &real);

    let target = link.join("secret.key");
    let error = PrivateFile::create(&target).expect_err("must refuse to create through a junction");
    assert_eq!(error.kind(), "unsupported_object");
    assert!(
        !real.join("secret.key").exists(),
        "nothing may be created on the far side of the junction"
    );
}

#[test]
fn a_private_directory_chain_protects_each_created_level() {
    let sandbox = Sandbox::new("chain");
    let leaf = sandbox.path("state/host/exit-receipts");
    let directory = create_private_dir_all(&leaf).expect("chain");
    assert_eq!(directory.path(), leaf.as_path());

    // Each level this call created must verify on its own.
    for level in ["state", "state/host", "state/host/exit-receipts"] {
        let report = verify_private_dir(&sandbox.path(level)).expect(level);
        assert_eq!(report.principal_list().len(), 3, "level {level}");
    }
}

/// Read the object's raw rule through `icacls`, so a comparison is made on text produced by
/// the operating system rather than by the adapter under test.
fn describe_raw(path: &Path) -> String {
    let output = std::process::Command::new("icacls")
        .arg(path)
        .output()
        .expect("run icacls");
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Create a directory junction without needing a privilege: `mklink /J` is a reparse point
/// that a standard user may create.
fn make_directory_junction(link: &Path, target: &Path) {
    let status = std::process::Command::new("cmd")
        .arg("/c")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .status()
        .expect("run mklink");
    assert!(status.success(), "mklink /J must succeed for a synthetic junction");
    assert!(link.exists(), "the junction must exist");
}
