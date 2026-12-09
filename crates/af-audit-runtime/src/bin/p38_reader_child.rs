//! P38 supervised reader/writer/GC coordination child
//! (AF-PHASE-P38-EXECUTION@1 §7).
//!
//! A deliberately small, line-oriented independent process used by the
//! cross-process reader-quiescence tests. Every subcommand opens its own
//! handles through the same public surface a restarted reader or maintenance
//! process would use, acquires its own shared/exclusive lock, and prints
//! deterministic `P38_*` result and `P38_PHASE <token>` lines. It never sleeps,
//! polls or touches paths outside the sandbox handed to it, and it has no
//! production authority surface.
//!
//! Subcommands:
//! - `shared-hold <root> <store> <owner> <scope>` (interactive stdin session)
//! - `shared-probe <root> <store> <owner> <scope>`
//! - `exclusive-probe <root> <store> <owner>`
//! - `classify <root> <store> <owner>`
//! - `head <root> <store> <owner> <scope>`
//! - `read-gen <root> <store> <owner> <scope> <generation>`
//! - `query <root> <store> <owner> <scope> <tx>`
//! - `gc <root> <store> <owner>`
//! - `dup-hold <root>` (raw descriptor lifetime experiment)

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{
    LocalWriterEpoch, WRITER_LOCK_NAME, WriterLockRecord,
};
use af_audit_runtime::durable::{
    DurableTransactionQuery, LocalHistoryMaintenance, VerifiedLocalReadSession,
    classify_maintenance_access,
};
use af_audit_runtime::kernel_reader::{LocalKernelReaderGuard, ReaderLockRecord};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

const SUPERVISOR: &str = "p38-supervisor";

fn reader_record(store: &str, owner: &str, scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        store,
        owner,
        &format!("p38-run-{}-{}", store, std::process::id()),
        scope,
        std::process::id(),
    )
    .expect("valid reader lock record")
}

fn run_shared_probe(args: &[String]) -> ExitCode {
    let [root, store, owner, scope] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    match LocalKernelReaderGuard::try_acquire(Path::new(root), record) {
        af_audit_runtime::kernel_reader::LocalReaderLockAcquisition::Acquired => {
            println!("P38_PROBE verdict=KERNEL_READER_LOCK_ACQUIRED");
            ExitCode::SUCCESS
        }
        af_audit_runtime::kernel_reader::LocalReaderLockAcquisition::Contended => {
            println!("P38_PROBE verdict=KERNEL_READER_LOCK_CONTENDED code=RQV-002");
            ExitCode::from(1)
        }
        af_audit_runtime::kernel_reader::LocalReaderLockAcquisition::Rejected(rqv) => {
            println!(
                "P38_PROBE verdict=KERNEL_READER_LOCK_REJECTED code={}",
                rqv.code()
            );
            ExitCode::from(1)
        }
    }
}

fn run_exclusive_probe(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let run = format!("p38-probe-{}-{}", store, std::process::id());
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
    match LocalKernelWriterGuard::try_acquire(Path::new(root), record) {
        af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Acquired => {
            println!("P38_PROBE verdict=KERNEL_WRITER_LOCK_ACQUIRED");
            ExitCode::SUCCESS
        }
        af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Contended => {
            println!("P38_PROBE verdict=KERNEL_WRITER_LOCK_CONTENDED code=KLV-001");
            ExitCode::from(1)
        }
        af_audit_runtime::kernel_writer::LocalWriterLockAcquisition::Rejected(klv) => {
            println!(
                "P38_PROBE verdict=KERNEL_WRITER_LOCK_REJECTED code={}",
                klv.code()
            );
            ExitCode::from(1)
        }
    }
}

fn run_continuity(args: &[String]) -> ExitCode {
    let [root, store] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let verdict =
        match af_audit_runtime::durable::evaluate_continuity(Path::new(root), store, None, &[]) {
            Ok(verdict) => verdict,
            Err(error) => {
                println!("P38_ERROR code={}", error.code());
                return ExitCode::from(1);
            }
        };
    println!("P38_CONTINUITY verdict={}", verdict.as_str());
    ExitCode::SUCCESS
}

fn run_classify(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let verdict = classify_maintenance_access(Path::new(root), store, owner);
    let code = verdict
        .code()
        .map_or_else(|| "none".to_string(), |rqv| rqv.code().to_string());
    println!("P38_CLASSIFY verdict={} code={}", verdict.as_str(), code);
    ExitCode::SUCCESS
}

fn run_head(args: &[String]) -> ExitCode {
    let [root, store, owner, scope] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let mut session = match VerifiedLocalReadSession::open(Path::new(root), record) {
        Ok(session) => session,
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            return ExitCode::from(1);
        }
    };
    match session.read_current_head() {
        Ok((handle, receipt)) => {
            let view = handle.view();
            println!(
                "P38_HEAD gen={} rev={} tx={} lock_ino={} snap_ino={} current={}",
                view.generation(),
                view.state_revision(),
                handle.indexed_transactions(),
                receipt.lock_inode(),
                view.file_inode(),
                view.is_current_head()
            );
            println!("P38_PHASES {}", receipt.phases().join(","));
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_read_gen(args: &[String]) -> ExitCode {
    let [root, store, owner, scope, generation] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let Ok(generation) = generation.parse::<u64>() else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let mut session = match VerifiedLocalReadSession::open(Path::new(root), record) {
        Ok(session) => session,
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            return ExitCode::from(1);
        }
    };
    match session.read_generation(generation) {
        Ok((handle, _)) => {
            println!(
                "P38_GEN gen={} tx={} current={}",
                handle.view().generation(),
                handle.indexed_transactions(),
                handle.view().is_current_head()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_query(args: &[String]) -> ExitCode {
    let [root, store, owner, scope, tx] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    let mut session = match VerifiedLocalReadSession::open(Path::new(root), record) {
        Ok(session) => session,
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            return ExitCode::from(1);
        }
    };
    match session.query_transaction(tx) {
        Ok(DurableTransactionQuery::Found(entry)) => {
            println!(
                "P38_QUERY verdict=FOUND gen={} rev={} receipt={}",
                entry.commit_generation(),
                entry.commit_revision(),
                entry.receipt_identity()
            );
        }
        Ok(DurableTransactionQuery::HistoryUnknown) => {
            println!("P38_QUERY verdict=HISTORY_UNKNOWN");
        }
        Err(error) => {
            println!("P38_ERROR code={}", error.code());
            return ExitCode::from(1);
        }
    }
    ExitCode::SUCCESS
}

fn run_gc(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let root_path = Path::new(root);
    // Non-panicking acquisition: an active reader must surface as a stable
    // contention code, never a process panic (RQV-025).
    let run = format!("p38-gc-{}-{}", store, std::process::id());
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
    let kernel_guard = match LocalKernelWriterGuard::acquire(root_path, record) {
        Ok(guard) => guard,
        Err(af_audit_runtime::klv::KernelLocalWriterViolation::KernelLockContended) => {
            println!("P38_GC stage=PLAN code=KLV-001");
            return ExitCode::from(1);
        }
        Err(klv) => {
            println!("P38_GC stage=PLAN code={}", klv.code());
            return ExitCode::from(1);
        }
    };
    let mut engine =
        match LocalHistoryMaintenance::admit(root_path.to_path_buf(), store.clone(), owner.clone())
        {
            Ok(engine) => engine,
            Err(error) => {
                println!("P38_ERROR code={}", error.code());
                return ExitCode::from(1);
            }
        };
    let plan = match engine.plan(&kernel_guard, &BTreeSet::new()) {
        Ok(plan) => plan,
        Err(error) => {
            println!("P38_GC stage=PLAN code={}", error.code());
            return ExitCode::from(1);
        }
    };
    let quiescent = engine
        .quiescence_evidence()
        .is_some_and(af_audit_runtime::durable::ReaderQuiescenceEvidence::all_passed);
    println!(
        "P38_PLAN head={} eligible={} quiescent={}",
        plan.head_generation(),
        plan.eligible_paths().len(),
        quiescent
    );
    match engine.execute(&kernel_guard, &plan, &BTreeSet::new()) {
        Ok(report) => {
            println!(
                "P38_GC stage=EXECUTE outcome={} removed={} failed={} ack={}",
                report.outcome().as_str(),
                report.removed().len(),
                report.failed().len(),
                report.ack_stage()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P38_GC stage=EXECUTE code={}", error.code());
            ExitCode::from(1)
        }
    }
}

/// Interactive shared-lock holder driven by stdin commands. The parent uses
/// the printed phase lines as deterministic barriers instead of sleeps.
fn run_shared_hold(args: &[String]) -> ExitCode {
    let [root, store, owner, scope] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let record = reader_record(store, owner, scope);
    println!("P38_PHASE BEFORE_SHARED_LOCK");
    let mut guard = match LocalKernelReaderGuard::acquire(Path::new(root), record) {
        Ok(guard) => guard,
        Err(rqv) => {
            println!("P38_ERROR code={}", rqv.code());
            return ExitCode::from(1);
        }
    };
    let evidence = guard.evidence();
    println!(
        "P38_SHARED_ACQUIRED dev={} ino={} scope={}",
        evidence.lock_device(),
        evidence.lock_inode(),
        evidence.reader_scope_identity()
    );
    println!("P38_PHASE AFTER_SHARED_LOCK");
    std::io::stdout().flush().ok();

    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        let mut tokens = line.split_whitespace();
        match tokens.next() {
            Some("QUIT") | None => {
                println!("P38_BYE");
                std::io::stdout().flush().ok();
                break;
            }
            Some("RELEASE") => {
                match guard.release() {
                    Ok(()) => {
                        println!("P38_PHASE AFTER_READER_RELEASE");
                        println!("P38_RELEASED");
                    }
                    Err(rqv) => println!("P38_ERROR code={}", rqv.code()),
                }
                std::io::stdout().flush().ok();
            }
            Some("STATUS") => {
                println!("P38_STATUS held={}", guard.is_held());
                std::io::stdout().flush().ok();
            }
            Some(other) => {
                println!("P38_ERROR code=USAGE command={other}");
                std::io::stdout().flush().ok();
            }
        }
    }
    // Drop closes the descriptor and releases the flock if still held.
    drop(guard);
    ExitCode::SUCCESS
}

/// Raw descriptor-lifetime experiment (RL-05): open the lock file, take a
/// shared flock, duplicate the descriptor via `dup(2)`, then close the
/// original. The duplicated descriptor references the same open file
/// description, so the flock stays alive until every reference closes.
fn run_dup_hold(args: &[String]) -> ExitCode {
    let [root] = args else {
        eprintln!("P38_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let lock_path = Path::new(root).join(WRITER_LOCK_NAME);
    let Ok(original) = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
    else {
        println!("P38_ERROR code=RQV-003");
        return ExitCode::from(1);
    };
    if original.try_lock_shared().is_err() {
        println!("P38_ERROR code=RQV-002");
        return ExitCode::from(1);
    }
    // dup(2): the duplicated file descriptor shares the open file
    // description and therefore the held flock.
    let Ok(duplicated) = original.try_clone() else {
        println!("P38_ERROR code=RQV-003");
        return ExitCode::from(1);
    };
    // Close one reference without an explicit unlock. The duplicate keeps
    // the open file description (and its lock) alive.
    drop(original);
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("probe opens");
    let still_locked = matches!(probe.try_lock(), Err(std::fs::TryLockError::WouldBlock));
    println!("P38_DUP shared_lock_retained_after_original_close={still_locked}");
    // Closing the last reference must finally free the lock.
    drop(duplicated);
    let probe_two = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("second probe opens");
    let freed = probe_two.try_lock().is_ok();
    println!("P38_DUP lock_released_after_all_descriptors_close={freed}");
    if still_locked && freed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Vec<String> = arguments.collect();
    match command.as_str() {
        "shared-hold" => run_shared_hold(&args),
        "shared-probe" => run_shared_probe(&args),
        "exclusive-probe" => run_exclusive_probe(&args),
        "classify" => run_classify(&args),
        "continuity" => run_continuity(&args),
        "head" => run_head(&args),
        "read-gen" => run_read_gen(&args),
        "query" => run_query(&args),
        "gc" => run_gc(&args),
        "dup-hold" => run_dup_hold(&args),
        _ => {
            eprintln!("P38_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
