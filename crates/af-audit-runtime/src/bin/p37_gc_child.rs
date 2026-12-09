//! P37 supervised history-maintenance child (AF-PHASE-P37-EXECUTION@1 §9).
//!
//! A deliberately small, line-oriented independent process used by the
//! cross-process reclamation and recovery tests. Every subcommand opens its
//! own handles through the same public surface a restarted maintenance
//! process would use, acquires its own kernel guard for mutating work, and
//! prints deterministic `P37_*` result lines. It never sleeps, polls or
//! touches paths outside the sandbox handed to it, and it has no production
//! authority surface.
//!
//! Subcommands:
//! - `head <root> <store>`
//! - `files <root> <store> <owner>`
//! - `gc <root> <store> <owner> [fault-stage]`
//! - `query <root> <store> <tx>`
//! - `continuity <root> <store>`

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableTransactionQuery, LocalDurableTransactionStore,
    LocalHistoryMaintenance, MaintenanceFaultPoint, MaintenanceOutcome, SandboxFileClass,
    VerifiedLocalBootstrapSession, classify_v1_static, evaluate_continuity, inspect_inventory,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

const SUPERVISOR: &str = "p37-supervisor";
/// Stable on-disk owner-marker name (the runtime constant is crate-private).
const OWNER_MARKER: &str = "p33.owner";

/// Reads the sandbox owner marker for subcommands that receive no owner arg.
fn read_owner(root: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(root.join(OWNER_MARKER)).map_err(|e| e.to_string())?;
    Ok(raw.trim().to_string())
}

/// P40: recovers a committed V1 handle only through a protected bootstrap.
fn protected_handle(
    root: &Path,
    store: &str,
    owner: &str,
) -> Result<LocalDurableTransactionStore, String> {
    let pid = std::process::id();
    let record = ReaderLockRecord::new(
        store,
        owner,
        &format!("p37-child-run-{pid}"),
        &format!("p37-child-scope-{pid}"),
        pid,
    )
    .map_err(|error| error.code().to_string())?;
    let mut session =
        VerifiedLocalBootstrapSession::open(root, record, BootstrapLockMode::CooperativeExisting)
            .map_err(|error| error.code().to_string())?;
    let observation = session
        .bootstrap_v1()
        .map_err(|error| error.code().to_string())?;
    observation
        .into_store_handle()
        .ok_or_else(|| "BOV-043".to_string())
}

fn guard(root: &Path, store: &str, owner: &str) -> LocalKernelWriterGuard {
    let run = format!("p37-child-{}-{}", store, std::process::id());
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
    LocalKernelWriterGuard::acquire(root, record).expect("child guard acquisition")
}

fn parse_fault(token: &str) -> Option<MaintenanceFaultPoint> {
    Some(match token {
        "BeforeRootEnumeration" => MaintenanceFaultPoint::BeforeRootEnumeration,
        "AfterRootEnumeration" => MaintenanceFaultPoint::AfterRootEnumeration,
        "BeforeReclamationPlan" => MaintenanceFaultPoint::BeforeReclamationPlan,
        "AfterReclamationPlan" => MaintenanceFaultPoint::AfterReclamationPlan,
        "BeforePointerRevalidation" => MaintenanceFaultPoint::BeforePointerRevalidation,
        "PointerRevalidationFailure" => MaintenanceFaultPoint::PointerRevalidationFailure,
        "BeforeFirstFileRemoval" => MaintenanceFaultPoint::BeforeFirstFileRemoval,
        "RemovalFailure" => MaintenanceFaultPoint::RemovalFailure,
        "AfterPartialRemoval" => MaintenanceFaultPoint::AfterPartialRemoval,
        "BeforeDirectorySync" => MaintenanceFaultPoint::BeforeDirectorySync,
        "DirectorySyncFailure" => MaintenanceFaultPoint::DirectorySyncFailure,
        "AfterDirectorySync" => MaintenanceFaultPoint::AfterDirectorySync,
        "BeforeMaintenanceAck" => MaintenanceFaultPoint::BeforeMaintenanceAck,
        "MaintenanceAckLoss" => MaintenanceFaultPoint::MaintenanceAckLoss,
        "RecoveryDuringPartialMaintenance" => {
            MaintenanceFaultPoint::RecoveryDuringPartialMaintenance
        }
        "UnknownFileEncountered" => MaintenanceFaultPoint::UnknownFileEncountered,
        "ForeignOwnerEncountered" => MaintenanceFaultPoint::ForeignOwnerEncountered,
        "ReaderReferencePresent" => MaintenanceFaultPoint::ReaderReferencePresent,
        "TransactionIndexIntegrityFailure" => {
            MaintenanceFaultPoint::TransactionIndexIntegrityFailure
        }
        "CapacityExhausted" => MaintenanceFaultPoint::CapacityExhausted,
        _ => return None,
    })
}

fn run_head(args: &[String]) -> ExitCode {
    let [root, store] = args else {
        eprintln!("P37_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    // P40: head inspection is authority-free static classification.
    match classify_v1_static(Path::new(root), store) {
        Ok(observation) if observation.verdict == "DURABLE_COMMITTED_V1" => {
            let generation = observation
                .generation
                .map_or_else(|| "-".to_string(), |v| v.to_string());
            let revision = observation
                .state_revision
                .map_or_else(|| "-".to_string(), |v| v.to_string());
            println!("P37_HEAD verdict=DURABLE_COMMITTED_V1 gen={generation} rev={revision}");
            ExitCode::SUCCESS
        }
        Ok(observation) => {
            println!("P37_HEAD verdict={} gen=- rev=-", observation.verdict);
            ExitCode::from(1)
        }
        Err(error) => {
            println!("P37_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_files(args: &[String]) -> ExitCode {
    let [root, store, owner] = args else {
        eprintln!("P37_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match inspect_inventory(Path::new(root), store, owner) {
        Ok(inventory) => {
            let current = inventory
                .records()
                .iter()
                .filter(|row| row.file_class() == SandboxFileClass::CurrentGeneration)
                .count();
            let historical = inventory
                .records()
                .iter()
                .filter(|row| {
                    matches!(
                        row.file_class(),
                        SandboxFileClass::HistoricalGeneration
                            | SandboxFileClass::PreviousGeneration
                    )
                })
                .count();
            let unknown = inventory.unknown_records().len();
            println!(
                "P37_FILES records={} current={current} historical={historical} unknown={unknown} pointer={:?}",
                inventory.records().len(),
                inventory.pointer_generation()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P37_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_gc(args: &[String]) -> ExitCode {
    let [root, store, owner, rest @ ..] = args else {
        eprintln!("P37_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let root_path = Path::new(root);
    let fault = rest.first().and_then(|token| parse_fault(token));
    let kernel_guard = guard(root_path, store, owner);
    let mut engine =
        match LocalHistoryMaintenance::admit(root_path.to_path_buf(), store.clone(), owner.clone())
        {
            Ok(engine) => engine,
            Err(error) => {
                println!("P37_ERROR code={}", error.code());
                return ExitCode::from(1);
            }
        };
    if let Some(point) = fault {
        engine.set_fault(point);
    }
    let plan = match engine.plan(&kernel_guard, &BTreeSet::new()) {
        Ok(plan) => plan,
        Err(error) => {
            println!("P37_GC stage=PLAN code={}", error.code());
            return ExitCode::from(1);
        }
    };
    println!(
        "P37_PLAN head={} eligible={}",
        plan.head_generation(),
        plan.eligible_paths().len()
    );
    match engine.execute(&kernel_guard, &plan, &BTreeSet::new()) {
        Ok(report) => {
            println!(
                "P37_GC stage=EXECUTE outcome={} removed={} failed={} ack={}",
                report.outcome().as_str(),
                report.removed().len(),
                report.failed().len(),
                report.ack_stage()
            );
            if report.outcome() == MaintenanceOutcome::Partial {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(error) => {
            println!("P37_GC stage=EXECUTE code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_query(args: &[String]) -> ExitCode {
    let [root, store, tx] = args else {
        eprintln!("P37_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    // The query needs a real handle, so it takes the protected path and
    // recovers the owner from the sandbox marker (no owner argument provided).
    let Ok(owner) = read_owner(Path::new(root)) else {
        println!("P37_ERROR code=RQV-007");
        return ExitCode::from(1);
    };
    let Ok(handle) = protected_handle(Path::new(root), store, &owner)
        .inspect_err(|code| println!("P37_ERROR code={code}"))
    else {
        return ExitCode::from(1);
    };
    match handle.query_transaction(tx) {
        DurableTransactionQuery::Found(entry) => {
            println!(
                "P37_QUERY verdict=FOUND gen={} rev={} receipt={}",
                entry.commit_generation(),
                entry.commit_revision(),
                entry.receipt_identity()
            );
        }
        DurableTransactionQuery::HistoryUnknown => {
            println!("P37_QUERY verdict=HISTORY_UNKNOWN");
        }
    }
    ExitCode::SUCCESS
}

fn run_continuity(args: &[String]) -> ExitCode {
    let [root, store] = args else {
        eprintln!("P37_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match evaluate_continuity(Path::new(root), store, None, &[]) {
        Ok(verdict) => {
            println!("P37_CONTINUITY verdict={}", verdict.as_str());
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P37_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Vec<String> = arguments.collect();
    match command.as_str() {
        "head" => run_head(&args),
        "files" => run_files(&args),
        "gc" => run_gc(&args),
        "query" => run_query(&args),
        "continuity" => run_continuity(&args),
        _ => {
            eprintln!("P37_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
