#![cfg(unix)]
//! The unix side of the same adapter contract.
//!
//! AR-02A adds a Windows mechanism; it must not change what Linux already guaranteed.
//! These cases pin the pre-existing rule so the shared call site cannot drift:
//! `0600` for a private file, `0700` for a private directory, and a read-time refusal for
//! anything that grants group or other access.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use af_platform_win::{
    ObjectKind, PrivateFile, PrivateMaterialError, backend_id, contract_id,
    create_private_dir_all, ensure_private_dir_all, harden_private_dir, verify_private_dir,
    verify_private_file,
};

static SANDBOX_COUNTER: AtomicU32 = AtomicU32::new(0);

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Self {
        let unique = SANDBOX_COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "af-platform-posix-{:08x}-{unique:04}-{label}",
            std::process::id()
        ));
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

fn mode_of(path: &Path) -> u32 {
    std::fs::symlink_metadata(path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn the_posix_contract_identity_is_pinned() {
    assert_eq!(contract_id(), "af-private-material/1:posix_mode:owner-only");
    assert_eq!(backend_id(), "posix_mode");
}

#[test]
fn a_private_file_is_created_with_mode_0600() {
    let sandbox = Sandbox::new("file");
    let target = sandbox.path("supervision.key");
    let report = {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(b"secret").expect("write");
        file.sync_all().expect("sync");
        file.report().clone()
    };
    assert_eq!(mode_of(&target), 0o600);
    assert_eq!(report.kind(), ObjectKind::File);
    assert_eq!(report.observed_mode(), Some(0o600));
    assert!(report.inheritance_protected());
    assert_eq!(
        report.grants()[0].role(),
        af_platform_win::GrantRole::FilesystemOwner
    );
}

#[test]
fn a_private_directory_chain_is_created_with_mode_0700() {
    let sandbox = Sandbox::new("dir");
    let leaf = sandbox.path("state/host/receipts");
    create_private_dir_all(&leaf).expect("create chain");
    for level in ["state", "state/host", "state/host/receipts"] {
        assert_eq!(mode_of(&sandbox.path(level)), 0o700, "level {level}");
        verify_private_dir(&sandbox.path(level)).expect(level);
    }
}

#[test]
fn a_loosened_file_is_refused_by_the_read_time_check() {
    let sandbox = Sandbox::new("loosened");
    let target = sandbox.path("receipt.json");
    {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(b"{}").expect("write");
    }
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).expect("chmod");

    let error = verify_private_file(&target, 4096).expect_err("0644 must be refused");
    assert_eq!(error.kind(), "not_private");
    assert!(error.is_disclosure_risk());
    assert!(error.to_string().contains("0644"), "got {error}");
}

#[test]
fn a_child_written_by_plain_std_is_refused_because_the_umask_is_not_the_contract() {
    let sandbox = Sandbox::new("child");
    let parent = sandbox.path("host");
    create_private_dir_all(&parent).expect("parent");
    let child = parent.join("plain-child.json");
    std::fs::write(&child, b"{}").expect("write child");

    // The child's mode is whatever the process umask produced; unless it happens to be
    // private, the read-time check must refuse it. Either way the parent's mode is intact.
    match verify_private_file(&child, 4096) {
        Ok(report) => assert_eq!(report.observed_mode(), Some(0o600)),
        Err(error) => assert_eq!(error.kind(), "not_private"),
    }
    assert_eq!(mode_of(&parent), 0o700);
}

#[test]
fn harden_private_dir_repairs_an_existing_directory_and_ensure_refuses_it_first() {
    let sandbox = Sandbox::new("harden");
    let target = sandbox.path("existing");
    std::fs::create_dir(&target).expect("mkdir");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let error = ensure_private_dir_all(&target).expect_err("0755 must be refused");
    assert_eq!(error.kind(), "not_private");
    assert_eq!(mode_of(&target), 0o755, "a refusal must not change the mode");

    harden_private_dir(&target).expect("harden");
    assert_eq!(mode_of(&target), 0o700);
    verify_private_dir(&target).expect("verify after harden");
}

#[test]
fn already_existing_and_missing_parent_cases_are_typed() {
    let sandbox = Sandbox::new("edges");
    let existing = sandbox.path("existing.json");
    std::fs::write(&existing, b"{}").expect("write");
    assert_eq!(
        PrivateFile::create(&existing)
            .expect_err("existing file")
            .kind(),
        "already_exists"
    );

    let missing = sandbox.path("absent/secret.key");
    let error = PrivateFile::create(&missing).expect_err("missing parent");
    assert_eq!(error.kind(), "io");
    assert!(!missing.exists());
}

#[test]
fn a_symlink_is_refused_rather_than_followed() {
    let sandbox = Sandbox::new("symlink");
    let real = sandbox.path("real.json");
    {
        let mut file = PrivateFile::create(&real).expect("create");
        file.write_all(b"{}").expect("write");
    }
    let link = sandbox.path("link.json");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");

    let error = verify_private_file(&link, 4096).expect_err("a symlink must be refused");
    assert_eq!(error.kind(), "unsupported_object");
    assert_eq!(mode_of(&real), 0o600, "the real object must be untouched");
}

#[test]
fn an_oversized_file_is_refused() {
    let sandbox = Sandbox::new("oversize");
    let target = sandbox.path("big.json");
    {
        let mut file = PrivateFile::create(&target).expect("create");
        file.write_all(&vec![b'a'; 128]).expect("write");
    }
    let error = verify_private_file(&target, 64).expect_err("oversized");
    assert_eq!(error.kind(), "size_exceeded");
}

#[test]
fn a_directory_is_not_accepted_as_a_file() {
    let sandbox = Sandbox::new("kind");
    let directory = sandbox.path("host");
    create_private_dir_all(&directory).expect("dir");
    assert_eq!(
        verify_private_file(&directory, 4096)
            .expect_err("directory as file")
            .kind(),
        "unsupported_object"
    );
    let file = sandbox.path("state.json");
    {
        let mut handle = PrivateFile::create(&file).expect("file");
        handle.write_all(b"x").expect("write");
    }
    assert_eq!(
        verify_private_dir(&file)
            .expect_err("file as directory")
            .kind(),
        "unsupported_object"
    );
    let _ = PrivateMaterialError::kind;
}
