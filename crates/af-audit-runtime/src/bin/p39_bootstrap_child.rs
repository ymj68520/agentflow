//! P39 supervised bootstrap/writer/GC race child
//! (AF-PHASE-P39-EXECUTION@1 §7).
//!
//! A deliberately small, line-oriented independent process used by the
//! cross-process bootstrap consistency tests. Every subcommand opens its own
//! handles through the same public surface a restarted reader or writer
//! process would use, and prints deterministic `P39_*` result and
//! `P39_PHASE <token>` lines. It never sleeps, polls or touches paths outside
//! the sandbox handed to it, and it has no production authority surface.
//!
//! Subcommands:
//! - `admission <root> <store> <owner>`
//! - `access <root> <owner>`
//! - `bootstrap <root> <store> <owner> <scope> [ro|rw]`
//! - `bootstrap-v1 <root> <store> <owner> <scope> [ro|rw]`
//! - `bootstrap-v0 <root> <store> <owner> <scope> [ro|rw]`
//! - `hold <root> <store> <owner> <scope> [ro|rw]` (interactive stdin session)
//! - `writer-hold <root> <store> <owner>` (interactive exclusive session)
//! - `legacy-open <root> <store>` (P40 retired entry: EBV-001 on a committed head)
//! - `commit-stale <root> <store> <owner> <scope> <tx>`
//! - `gc <root> <store> <owner>`

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::GenesisRequest;
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapOutcome, LocalDurableTransactionStore, LocalHistoryMaintenance,
    VerifiedLocalBootstrapSession, classify_bootstrap_access, classify_bootstrap_admission,
    protected_bootstrap, resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

const SUPERVISOR: &str = "p39-supervisor";

/// Writes one line without panicking when the supervisor closed the read end
/// of the pipe early; line-protocol ordering is the barrier, not this write.
fn say(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn reader_record(store: &str, owner: &str, scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        store,
        owner,
        &format!("p39-run-{}-{}", store, std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader lock record")
}

fn lock_mode(token: Option<&String>) -> BootstrapLockMode {
    match token.map(String::as_str) {
        Some("rw") => BootstrapLockMode::CooperativeExisting,
        _ => BootstrapLockMode::ReadOnlyExisting,
    }
}

fn empty_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p39-child", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Deterministic genesis request shared across p39 child invocations for one
/// store; pid-free so a restarted process derives the identical identity (P43).
fn child_request(store: &str, owner: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p39-namespace-{store}"),
        store_identity: store.to_string(),
        owner_identity: owner.to_string(),
        test_run_id: format!("p39-child-{store}"),
        initial_epoch: 1,
        canonical_material: format!("p39-child-genesis-{store}"),
    }
}

fn run_admission(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let admission = classify_bootstrap_admission(Path::new(root), store, owner);
    let code = admission
        .code()
        .map_or_else(|| "none".to_string(), |bov| bov.code().to_string());
    println!("P39_ADMISSION verdict={} code={}", admission.as_str(), code);
    ExitCode::SUCCESS
}

fn run_access(args: &[String]) -> ExitCode {
    let [root, owner] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let verdict = classify_bootstrap_access(Path::new(root), owner);
    let code = verdict
        .code()
        .map_or_else(|| "none".to_string(), |bov| bov.code().to_string());
    println!("P39_ACCESS verdict={} code={}", verdict.as_str(), code);
    ExitCode::SUCCESS
}

fn print_observation(
    observation: &af_audit_runtime::durable::ProtectedBootstrapObservation,
) -> ExitCode {
    let view = observation.view();
    let receipt = observation.receipt();
    println!(
        "P39_BOOTSTRAP verdict={} version={} gen={} rev={} tx={} lock_ino={} snap_ino={} handle={} mode={}",
        observation.verdict(),
        view.version().as_str(),
        view.generation(),
        view.state_revision(),
        view.indexed_transactions(),
        receipt.lock_inode(),
        view.file_inode(),
        observation.store_handle().is_some(),
        receipt.lock_mode()
    );
    println!("P39_PHASES {}", receipt.phases().join(","));
    ExitCode::SUCCESS
}

fn run_bootstrap(args: &[String], explicit: Option<&str>) -> ExitCode {
    let [root, store, owner, scope, mode @ ..] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let mode = lock_mode(mode.first());
    let outcome = match protected_bootstrap(Path::new(root), record, mode) {
        Ok(outcome) => outcome,
        Err(error) => {
            println!("P39_ERROR code={}", error.code());
            return ExitCode::from(1);
        }
    };
    match outcome {
        BootstrapOutcome::EmptyNoPointer => {
            println!("P39_BOOTSTRAP verdict=BOOTSTRAP_EMPTY_NO_POINTER handle=false");
            ExitCode::SUCCESS
        }
        BootstrapOutcome::PreparedOnly => {
            println!("P39_BOOTSTRAP verdict=BOOTSTRAP_PREPARED_ONLY handle=false");
            ExitCode::SUCCESS
        }
        BootstrapOutcome::Observed(observation) => {
            if let Some(required) = explicit
                && observation.version().as_str() != required
            {
                println!(
                    "P39_ERROR code={} expected={}",
                    if required == "BOOTSTRAP_VERSION_V1" {
                        "BOV-043"
                    } else {
                        "BOV-008"
                    },
                    required
                );
                return ExitCode::from(1);
            }
            print_observation(&observation)
        }
    }
}

/// Interactive shared-lock holder; stdin lines are the deterministic barriers.
fn run_hold(args: &[String]) -> ExitCode {
    let [root, store, owner, scope, mode @ ..] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let mode = lock_mode(mode.first());
    say("P39_PHASE BEFORE_BOOTSTRAP_LOCK");
    let mut session = match VerifiedLocalBootstrapSession::open(Path::new(root), record, mode) {
        Ok(session) => session,
        Err(error) => {
            say(&format!("P39_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    say(&format!(
        "P39_BOOTSTRAP_ACQUIRED ino={} mode={}",
        session.lock_identity().inode(),
        session.lock_mode().as_str()
    ));
    say("P39_PHASE AFTER_BOOTSTRAP_LOCK");

    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        let mut tokens = line.split_whitespace();
        match tokens.next() {
            Some("QUIT") | None => {
                say("P39_BYE");
                break;
            }
            Some("BOOTSTRAP") => match session.bootstrap_current() {
                Ok(observation) => say(&format!(
                    "P39_OBSERVED gen={} rev={} snap_ino={}",
                    observation.view().generation(),
                    observation.view().state_revision(),
                    observation.view().file_inode()
                )),
                Err(error) => say(&format!("P39_ERROR code={}", error.code())),
            },
            Some("RELEASE") => match session.release_guard() {
                Ok(()) => {
                    say("P39_PHASE AFTER_GUARD_RELEASE");
                    say(&format!("P39_RELEASED held={}", session.is_held()));
                }
                Err(error) => say(&format!("P39_ERROR code={}", error.code())),
            },
            Some("STATUS") => {
                say(&format!("P39_STATUS held={}", session.is_held()));
            }
            Some(other) => {
                say(&format!("P39_ERROR code=USAGE command={other}"));
            }
        }
    }
    drop(session);
    ExitCode::SUCCESS
}

/// Interactive exclusive writer holder for race barriers.
fn run_writer_hold(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let run = format!("p39-writer-{}-{}", store, std::process::id());
    let record = WriterLockRecord::new(
        &run,
        SUPERVISOR,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    say("P39_PHASE BEFORE_WRITER_COMMIT");
    let guard = match LocalKernelWriterGuard::acquire(Path::new(root), record) {
        Ok(guard) => guard,
        Err(klv) => {
            say(&format!("P39_ERROR code={}", klv.code()));
            return ExitCode::from(1);
        }
    };
    say(&format!(
        "P39_WRITER_ACQUIRED ino={}",
        guard.identity().inode()
    ));
    say("P39_PHASE AFTER_WRITER_COMMIT");

    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        match line.split_whitespace().next() {
            Some("QUIT") | None => {
                say("P39_BYE");
                break;
            }
            Some("STATUS") => {
                say("P39_STATUS held=true");
            }
            Some(other) => {
                say(&format!("P39_ERROR code=USAGE command={other}"));
            }
        }
    }
    drop(guard);
    ExitCode::SUCCESS
}

/// The retired legacy recovery entry (P40). The symbol remains nameable for
/// source compatibility, but a committed head now fails closed with EBV-001
/// instead of producing a guardless success; only a pointer-less sandbox
/// returns an observational empty/prepared verdict with no handle.
fn run_legacy_open(args: &[String]) -> ExitCode {
    let [root, store] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match LocalDurableTransactionStore::open(Path::new(root), store) {
        Ok(outcome) => {
            println!(
                "P39_LEGACY verdict={} gen={:?} rev={:?} handle={} lock=none",
                outcome.verdict.as_str(),
                outcome.generation,
                outcome.state_revision,
                outcome.store.is_some()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P39_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

/// Bootstraps through the protected path, then attempts a commit on the
/// recovered handle under a fresh writer guard. When another process advanced
/// the head in between, the disk-head CAS rejects the stale handle (DTI-017);
/// the bootstrap itself never confers write authority.
fn run_commit_stale(args: &[String]) -> ExitCode {
    let [root, store, owner, scope, tx] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let outcome = match protected_bootstrap(
        Path::new(root),
        record,
        BootstrapLockMode::CooperativeExisting,
    ) {
        Ok(BootstrapOutcome::Observed(observation)) => observation,
        Ok(_) => {
            println!("P39_COMMIT stage=BOOTSTRAP code=BOV-018");
            return ExitCode::from(1);
        }
        Err(error) => {
            println!("P39_COMMIT stage=BOOTSTRAP code={}", error.code());
            return ExitCode::from(1);
        }
    };
    let Some(handle) = outcome.into_store_handle() else {
        println!("P39_COMMIT stage=BOOTSTRAP code=BOV-043");
        return ExitCode::from(1);
    };
    let run = format!("p39-stale-{}-{}", store, std::process::id());
    let writer_record = WriterLockRecord::new(
        &run,
        SUPERVISOR,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    let guard = match LocalKernelWriterGuard::acquire(Path::new(root), writer_record) {
        Ok(guard) => guard,
        Err(klv) => {
            println!("P39_COMMIT stage=LOCK code={}", klv.code());
            return ExitCode::from(1);
        }
    };
    let authority =
        match resolve_local_store_authority(Path::new(root), &child_request(store, owner)) {
            Ok(authority) => authority,
            Err(error) => {
                println!("P39_COMMIT stage=AUTHORITY code={}", error.code());
                return ExitCode::from(1);
            }
        };
    let mut store_handle = handle;
    let state = empty_state(&format!("{tx}-material"));
    match store_handle.commit_with_local_store_authority(&authority, &guard, &state, tx, None, 1) {
        Ok(receipt) => {
            println!(
                "P39_COMMIT stage=COMMIT outcome={} gen={}",
                receipt.outcome.as_str(),
                receipt.generation
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P39_COMMIT stage=COMMIT code={}", error.code());
            ExitCode::from(1)
        }
    }
}

/// Interactive stale-handle scenario (BR-11): protected bootstrap, release
/// the shared lock while keeping the owned handle, then park until the
/// supervisor asks for a commit. Another process can advance the head while
/// this child parks; the later commit must lose the disk-head CAS.
fn run_stale_hold(args: &[String]) -> ExitCode {
    let [root, store, owner, scope] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let outcome = match protected_bootstrap(
        Path::new(root),
        record,
        BootstrapLockMode::CooperativeExisting,
    ) {
        Ok(BootstrapOutcome::Observed(observation)) => observation,
        Ok(_) => {
            say("P39_ERROR code=BOV-018");
            return ExitCode::from(1);
        }
        Err(error) => {
            say(&format!("P39_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    let observed_generation = outcome.view().generation();
    let Some(handle) = outcome.into_store_handle() else {
        say("P39_ERROR code=BOV-043");
        return ExitCode::from(1);
    };
    // The owned decoded state is self-contained: release the shared lock
    // before parking so the supervisor can advance the head.
    let mut store_handle = handle;
    say(&format!("P39_STALE_READY gen={observed_generation}"));

    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        let mut tokens = line.split_whitespace();
        match tokens.next() {
            Some("QUIT") | None => {
                say("P39_BYE");
                break;
            }
            Some("COMMIT") => {
                let Some(tx) = tokens.next() else {
                    say("P39_ERROR code=USAGE");
                    continue;
                };
                let run = format!("p39-stale-{}-{}", store, std::process::id());
                let writer_record = WriterLockRecord::new(
                    &run,
                    SUPERVISOR,
                    store,
                    owner,
                    &format!("{run}-start"),
                    LocalWriterEpoch::from_u64(1),
                    std::process::id(),
                    CrashChildRole::Writer.as_str(),
                )
                .expect("valid writer lock record");
                match LocalKernelWriterGuard::acquire(Path::new(root), writer_record) {
                    Ok(guard) => {
                        let authority = match resolve_local_store_authority(
                            Path::new(root),
                            &child_request(store, owner),
                        ) {
                            Ok(authority) => authority,
                            Err(error) => {
                                say(&format!("P39_STALE_COMMIT code={}", error.code()));
                                continue;
                            }
                        };
                        let state = empty_state(&format!("{tx}-material"));
                        match store_handle.commit_with_local_store_authority(
                            &authority, &guard, &state, tx, None, 1,
                        ) {
                            Ok(receipt) => say(&format!(
                                "P39_STALE_COMMIT outcome={} gen={}",
                                receipt.outcome.as_str(),
                                receipt.generation
                            )),
                            Err(error) => {
                                say(&format!("P39_STALE_COMMIT code={}", error.code()));
                            }
                        }
                    }
                    Err(klv) => say(&format!("P39_STALE_COMMIT code={}", klv.code())),
                }
            }
            Some(other) => say(&format!("P39_ERROR code=USAGE command={other}")),
        }
    }
    ExitCode::SUCCESS
}

/// One GC maintenance cycle; contention is a stable code, never a panic.
fn run_gc(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P39_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let root_path = Path::new(root);
    let run = format!("p39-gc-{}-{}", store, std::process::id());
    let record = WriterLockRecord::new(
        &run,
        SUPERVISOR,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    let guard = match LocalKernelWriterGuard::acquire(root_path, record) {
        Ok(guard) => guard,
        Err(af_audit_runtime::klv::KernelLocalWriterViolation::KernelLockContended) => {
            println!("P39_GC stage=PLAN code=KLV-001");
            return ExitCode::from(1);
        }
        Err(klv) => {
            println!("P39_GC stage=PLAN code={}", klv.code());
            return ExitCode::from(1);
        }
    };
    let mut engine =
        match LocalHistoryMaintenance::admit(root_path.to_path_buf(), store.clone(), owner.clone())
        {
            Ok(engine) => engine,
            Err(error) => {
                println!("P39_ERROR code={}", error.code());
                return ExitCode::from(1);
            }
        };
    let plan = match engine.plan(&guard, &BTreeSet::new()) {
        Ok(plan) => plan,
        Err(error) => {
            println!("P39_GC stage=PLAN code={}", error.code());
            return ExitCode::from(1);
        }
    };
    println!(
        "P39_PLAN head={} eligible={}",
        plan.head_generation(),
        plan.eligible_paths().len()
    );
    match engine.execute(&guard, &plan, &BTreeSet::new()) {
        Ok(report) => {
            println!(
                "P39_GC stage=EXECUTE outcome={} removed={} failed={}",
                report.outcome().as_str(),
                report.removed().len(),
                report.failed().len()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P39_GC stage=EXECUTE code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Vec<String> = arguments.collect();
    match command.as_str() {
        "admission" => run_admission(&args),
        "access" => run_access(&args),
        "bootstrap" => run_bootstrap(&args, None),
        "bootstrap-v1" => run_bootstrap(&args, Some("BOOTSTRAP_VERSION_V1")),
        "bootstrap-v0" => run_bootstrap(&args, Some("BOOTSTRAP_VERSION_V0")),
        "hold" => run_hold(&args),
        "writer-hold" => run_writer_hold(&args),
        "legacy-open" => run_legacy_open(&args),
        "commit-stale" => run_commit_stale(&args),
        "stale-hold" => run_stale_hold(&args),
        "gc" => run_gc(&args),
        _ => {
            eprintln!("P39_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
