//! P46 supervised mutation-race child (AF-PHASE-P46-EXECUTION@1 §11).
//!
//! A small line-oriented independent process that exercises the unified
//! cleanup/commit exclusion domain from outside the test process. The role
//! set is fixed and every role is bound to the sandbox path handed to it:
//! there is deliberately no generic shell or command executor.
//!
//! Roles:
//! - `writer-hold <root> <owner> <barrier-dir>`: acquire the kernel writer
//!   guard (the same exclusive `flock` a commit/genesis/maintenance holder
//!   takes), publish a `writer-held` phase file, block until the supervisor
//!   creates `writer-release`, then drop the guard and exit.
//! - `cleanup-hold <root> <owner> <barrier-dir>`: the cleanup-side mirror used
//!   to prove a writer request defers while cleanup holds the domain.
//! - `cleanup-once <root> <owner>`: one linearized cleanup pass, printing the
//!   detailed `NO_CANDIDATES` / `CLEANUP_COMPLETED` / rejection verdict.
//!
//! Determinism: synchronization uses phase/barrier files with bounded
//! polling; no wall-clock value is printed, and every `P46_*` line is flushed
//! before the child blocks so the supervisor never reads a partial line.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{CleanupExclusionGuard, safe_cleanup_linearized};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

const STORE: &str = "p46-store";
const SUPERVISOR: &str = "p46-supervisor";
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
        say("P46_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let run = format!("p46-writer-hold-{}", std::process::id());
    let record = writer_record(&run, owner);
    let guard = match LocalKernelWriterGuard::acquire(Path::new(root), record) {
        Ok(guard) => guard,
        Err(error) => {
            say(&format!("P46_WRITER status=REJECTED code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    let barrier_dir = PathBuf::from(barrier);
    write_phase(&barrier_dir, "writer-held");
    say("P46_PHASE role=writer-hold phase=LOCK_HELD");
    if !wait_for_barrier(&barrier_dir.join("writer-release")) {
        say("P46_ERROR code=BARRIER_TIMEOUT");
        drop(guard);
        return ExitCode::from(1);
    }
    drop(guard);
    say("P46_WRITER status=RELEASED");
    ExitCode::SUCCESS
}

fn run_cleanup_hold(args: &[String]) -> ExitCode {
    let [root, _owner, barrier] = args else {
        say("P46_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let Ok(canonical) = std::fs::canonicalize(root) else {
        say("P46_ERROR code=SANDBOX_ROOT_NOT_APPROVED");
        return ExitCode::from(1);
    };
    let guard = match CleanupExclusionGuard::try_acquire(&canonical) {
        Ok(guard) => guard,
        Err(error) => {
            say(&format!(
                "P46_CLEANUP_HOLD status=REJECTED code={}",
                error.code()
            ));
            return ExitCode::from(1);
        }
    };
    let barrier_dir = PathBuf::from(barrier);
    write_phase(&barrier_dir, "cleanup-held");
    say("P46_PHASE role=cleanup-hold phase=LOCK_HELD");
    if !wait_for_barrier(&barrier_dir.join("cleanup-release")) {
        say("P46_ERROR code=BARRIER_TIMEOUT");
        drop(guard);
        return ExitCode::from(1);
    }
    drop(guard);
    say("P46_CLEANUP_HOLD status=RELEASED");
    ExitCode::SUCCESS
}

fn run_cleanup_once(args: &[String]) -> ExitCode {
    let [root, owner] = args else {
        say("P46_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match safe_cleanup_linearized(Path::new(root), owner) {
        Ok(outcome) => {
            say(&format!(
                "P46_CLEANUP status=OK kind={} lock={} candidates={} removed={}",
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
                "P46_CLEANUP status=REJECTED code={}",
                error.code()
            ));
            ExitCode::SUCCESS
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    match role.as_str() {
        "writer-hold" => run_writer_hold(&rest),
        "cleanup-hold" => run_cleanup_hold(&rest),
        "cleanup-once" => run_cleanup_once(&rest),
        _ => {
            say("P46_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
