//! P47 authority-boundary attack child (AF-PHASE-P47-PRODUCTION-BOUNDARY-
//! PREFLIGHT@1, step P47-3).
//!
//! A line-oriented independent process that exercises the *same real store
//! paths* the production guards use, from outside the test process. The role
//! set is fixed and every role is bound to the disposable sandbox root handed
//! to it: there is deliberately no generic shell or command executor.
//!
//! Role groups:
//! - cooperative roles (`writer-hold`, `cleanup-once`) reuse the real
//!   `LocalKernelWriterGuard` / `safe_cleanup_linearized` entry points;
//! - attack roles (`attack-*`) perform concrete same-UID filesystem
//!   operations that a hostile process running as the same unprivileged user
//!   can issue without participating in the lock protocol. Each operation is
//!   reported with its real syscall result, errno, before/after identities
//!   and digests. Nothing is mocked: the supervisor asserts on measured
//!   outcomes, including successful attacks that prove the boundary gap.
//!
//! All paths are containment-checked against the canonicalized root. The
//! binary never touches a path outside the disposable store and never takes
//! a privileged action.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::GenesisRequest;
use af_audit_runtime::durable::{resolve_local_store_authority, safe_cleanup_linearized};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const STORE: &str = "p47-store";
const SUPERVISOR: &str = "p47-supervisor";
const BARRIER_ATTEMPTS: u32 = 1200;
const BARRIER_SLEEP: Duration = Duration::from_millis(50);

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn wait_for_barrier(path: &Path) -> bool {
    for _ in 0..BARRIER_ATTEMPTS {
        if path.exists() {
            return true;
        }
        std::thread::sleep(BARRIER_SLEEP);
    }
    false
}

fn write_phase(barrier_dir: &Path, name: &str) {
    let _ = std::fs::create_dir_all(barrier_dir);
    let phase = barrier_dir.join(name);
    if let Ok(mut file) = std::fs::File::create(&phase) {
        let _ = file.write_all(b"held\n");
        let _ = file.sync_all();
    }
}

/// Canonicalizes the sandbox root and resolves a store-relative target,
/// refusing anything that escapes the disposable store.
fn contained(root: &str, relative: &str) -> Result<(PathBuf, PathBuf), ExitCode> {
    let canonical = std::fs::canonicalize(root).map_err(|_| {
        say("P47_ERROR code=SANDBOX_ROOT_NOT_APPROVED");
        ExitCode::from(1)
    })?;
    let target = canonical.join(relative);
    if !target.starts_with(&canonical) {
        say("P47_ERROR code=PATH_ESCAPES_SANDBOX");
        return Err(ExitCode::from(1));
    }
    Ok((canonical, target))
}

fn identity_line(label: &str, path: &Path) {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => say(&format!(
            "P47_IDENTITY label={label} dev={} inode={} symlink={}",
            metadata.dev(),
            metadata.ino(),
            metadata.file_type().is_symlink()
        )),
        Err(error) => say(&format!(
            "P47_IDENTITY label={label} absent=1 errno={}",
            error.raw_os_error().unwrap_or(-1)
        )),
    }
}

fn digest_of(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Some(format!("{:x}", hasher.finalize()))
}

fn digest_line(label: &str, path: &Path) {
    match digest_of(path) {
        Some(digest) => say(&format!("P47_DIGEST label={label} sha256={digest}")),
        None => say(&format!("P47_DIGEST label={label} absent=1")),
    }
}

fn report_result(case: &str, op: &str, result: &std::io::Result<()>) {
    match result {
        Ok(()) => say(&format!("P47_RESULT case={case} op={op} result=OK")),
        Err(error) => say(&format!(
            "P47_RESULT case={case} op={op} result=ERR errno={}",
            error.raw_os_error().unwrap_or(-1)
        )),
    }
}

fn writer_record(run: &str, owner: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer record")
}

fn run_writer_hold(args: &[String]) -> ExitCode {
    let [root, owner, barrier] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let run = format!("p47-writer-hold-{}", std::process::id());
    let guard = match LocalKernelWriterGuard::acquire(Path::new(root), writer_record(&run, owner)) {
        Ok(guard) => guard,
        Err(error) => {
            say(&format!("P47_WRITER status=REJECTED code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    let barrier_dir = PathBuf::from(barrier);
    write_phase(&barrier_dir, "writer-held");
    say("P47_PHASE role=writer-hold phase=LOCK_HELD");
    if !wait_for_barrier(&barrier_dir.join("writer-release")) {
        say("P47_ERROR code=BARRIER_TIMEOUT");
        drop(guard);
        return ExitCode::from(1);
    }
    drop(guard);
    say("P47_WRITER status=RELEASED");
    ExitCode::SUCCESS
}

fn run_cleanup_once(args: &[String]) -> ExitCode {
    let [root, owner] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match safe_cleanup_linearized(Path::new(root), owner) {
        Ok(outcome) => {
            say(&format!(
                "P47_CLEANUP status=OK kind={} lock={} candidates={} removed={}",
                outcome.kind().as_str(),
                outcome.lock_observation().as_str(),
                outcome.candidate_count(),
                outcome.removed().len()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            // A fail-closed rejection is the expected negative result; the
            // supervisor asserts the exact CMV/CPV/DLV code and zero removals.
            say(&format!(
                "P47_CLEANUP status=REJECTED code={}",
                error.code()
            ));
            ExitCode::SUCCESS
        }
    }
}

/// ATK-01: replace the lock pathname while the writer holds the flock on the
/// original inode. Success here is the documented same-UID counterexample.
fn run_attack_lock_replace(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-01";
    let [root, barrier] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let barrier_dir = PathBuf::from(barrier);
    if !wait_for_barrier(&barrier_dir.join("writer-held")) {
        say("P47_ERROR code=BARRIER_TIMEOUT");
        return ExitCode::from(1);
    }
    let (_, lock_path) = match contained(root, "writer.lock") {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    identity_line("lock-before", &lock_path);
    let unlink = std::fs::remove_file(&lock_path);
    report_result(CASE, "unlink-lock", &unlink);
    let recreate = std::fs::write(&lock_path, b"p47 hostile replacement lock\n");
    report_result(CASE, "recreate-lock", &recreate);
    identity_line("lock-after", &lock_path);
    ExitCode::SUCCESS
}

/// ATK-02: stage a distinct inode and rename it over the planned candidate.
fn run_attack_candidate_swap(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-02";
    let [root, relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (canonical, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    identity_line("candidate-before", &target);
    let replacement = canonical.join("p47-replacement.snap");
    let stage = std::fs::write(&replacement, b"p47 hostile replacement body\n");
    report_result(CASE, "stage-replacement", &stage);
    let rename = std::fs::rename(&replacement, &target);
    report_result(CASE, "rename-over-candidate", &rename);
    identity_line("candidate-after", &target);
    ExitCode::SUCCESS
}

/// ATK-03: rename the candidate's parent directory away and substitute a new
/// directory at the original pathname.
fn run_attack_parent_rename(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-03";
    let [root, relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (canonical, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let Some(parent) = target.parent() else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    identity_line("parent-before", parent);
    let evil = canonical.join("p47-evil-parent");
    let rename = std::fs::rename(parent, &evil);
    report_result(CASE, "rename-parent-away", &rename);
    let mkdir = std::fs::create_dir_all(parent);
    report_result(CASE, "recreate-parent", &mkdir);
    identity_line("parent-after", parent);
    identity_line("evil-parent", &evil);
    ExitCode::SUCCESS
}

/// ATK-04: truncate and overwrite the committed head/genesis bytes.
fn run_attack_head_overwrite(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-04";
    let [root, relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (_, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    digest_line("head-before", &target);
    let overwrite = std::fs::write(&target, b"p47 hostile head overwrite\n");
    report_result(CASE, "overwrite-head", &overwrite);
    digest_line("head-after", &target);
    ExitCode::SUCCESS
}

/// ATK-05: create a hardlink alias to a store object.
fn run_attack_hardlink(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-05";
    let [root, relative, alias_relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (_, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let (_, alias) = match contained(root, alias_relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    identity_line("hardlink-source", &target);
    let link = std::fs::hard_link(&target, &alias);
    report_result(CASE, "hardlink-alias", &link);
    identity_line("hardlink-alias", &alias);
    ExitCode::SUCCESS
}

/// ATK-06: relax object permissions as the owning UID.
fn run_attack_chmod(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-06";
    let [root, relative, mode_text] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (_, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let Ok(mode) = u32::from_str_radix(mode_text, 8) else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let chmod = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode));
    report_result(CASE, "chmod-relax", &chmod);
    identity_line("chmod-target", &target);
    ExitCode::SUCCESS
}

/// ATK-08: replace an object with a symlink pointing outside the store.
fn run_attack_symlink(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-08";
    let [root, relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (canonical, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    let outside = canonical.join("p47-outside-target");
    let _ = std::fs::write(&outside, b"p47 outside target body\n");
    let unlink = std::fs::remove_file(&target);
    report_result(CASE, "unlink-for-symlink", &unlink);
    let symlink = std::os::unix::fs::symlink(&outside, &target);
    report_result(CASE, "symlink-replace", &symlink);
    identity_line("symlink-after", &target);
    ExitCode::SUCCESS
}

/// ATK-09: rewrite the owner marker with a foreign owner identity.
fn run_attack_owner_marker(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-09";
    let [root] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (_, marker) = match contained(root, "p33.owner") {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    digest_line("owner-marker-before", &marker);
    let rewrite = std::fs::write(&marker, b"p47-foreign-owner\n");
    report_result(CASE, "rewrite-owner-marker", &rewrite);
    digest_line("owner-marker-after", &marker);
    ExitCode::SUCCESS
}

/// ATK-10: tamper an evidence/segment file; hash-chain detection is the
/// supervisor's job, this role only performs the real write.
fn run_attack_evidence(args: &[String]) -> ExitCode {
    const CASE: &str = "ATK-10";
    let [root, relative] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let (_, target) = match contained(root, relative) {
        Ok(pair) => pair,
        Err(code) => return code,
    };
    digest_line("evidence-before", &target);
    let tamper = std::fs::write(&target, b"p47 hostile evidence rewrite\n");
    report_result(CASE, "rewrite-evidence", &tamper);
    digest_line("evidence-after", &target);
    ExitCode::SUCCESS
}

/// ATK-04 detection role: resolves the local store authority from on-disk
/// genesis evidence. A tampered head/proof must fail closed here; this role
/// never mutates the store.
fn run_verify_authority(args: &[String]) -> ExitCode {
    let [root, owner, run_id, store_identity] = args else {
        say("P47_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let request = GenesisRequest {
        store_namespace: format!("p42-namespace-{run_id}"),
        store_identity: store_identity.clone(),
        owner_identity: owner.clone(),
        test_run_id: run_id.clone(),
        initial_epoch: 1,
        canonical_material: format!("{run_id}|empty-genesis-state"),
    };
    match resolve_local_store_authority(Path::new(root), &request) {
        Ok(authority) => say(&format!(
            "P47_AUTHORITY status=OK identity={} request={}",
            authority.store_identity(),
            authority.request_identity()
        )),
        Err(error) => say(&format!(
            "P47_AUTHORITY status=REJECTED code={}",
            error.code()
        )),
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    match role.as_str() {
        "writer-hold" => run_writer_hold(&rest),
        "cleanup-once" => run_cleanup_once(&rest),
        "verify-authority" => run_verify_authority(&rest),
        "attack-lock-replace" => run_attack_lock_replace(&rest),
        "attack-candidate-swap" => run_attack_candidate_swap(&rest),
        "attack-parent-rename" => run_attack_parent_rename(&rest),
        "attack-head-overwrite" => run_attack_head_overwrite(&rest),
        "attack-hardlink" => run_attack_hardlink(&rest),
        "attack-chmod" => run_attack_chmod(&rest),
        "attack-symlink" => run_attack_symlink(&rest),
        "attack-owner-marker" => run_attack_owner_marker(&rest),
        "attack-evidence" => run_attack_evidence(&rest),
        _ => {
            say("P47_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
