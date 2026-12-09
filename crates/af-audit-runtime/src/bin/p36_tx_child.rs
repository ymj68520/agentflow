//! P36 supervised transaction child (AF-PHASE-P36-EXECUTION@1 §8).
//!
//! A deliberately small, line-oriented independent process used by the
//! cross-process disk-head CAS and replay tests. Every subcommand opens its
//! own store handle through the same public recovery path a real restarted
//! writer would use, acquires its own kernel guard, and prints deterministic
//! `P36_*` result lines. It never sleeps, polls or touches paths outside the
//! sandbox handed to it, and it has no production authority surface.
//!
//! Subcommands:
//! - `head <root> <store>`
//! - `commit <root> <store> <owner> <fence> <tx> <label> <expected-rev|none> <authority-rev>`
//! - `commit-wait ...` (same arguments; prints `P36_PUBLISHED`, then blocks on
//!   stdin so the supervisor can SIGKILL it after a durable commit)
//! - `query <root> <store> <tx>`

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    BootstrapLockMode, DurableTransactionQuery, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, VerifiedLocalStoreAuthority, classify_v1_static,
    resolve_local_store_authority,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::io::Read as _;
use std::path::Path;
use std::process::ExitCode;

const SUPERVISOR: &str = "p36-supervisor";
/// Stable on-disk owner-marker name (the runtime constant is crate-private).
const OWNER_MARKER: &str = "p33.owner";

fn empty_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p36-child", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// Reads the sandbox owner marker so subcommands that receive no owner
/// argument can still build a reader record that passes owner validation.
fn read_owner(root: &Path) -> Result<String, String> {
    let raw = std::fs::read_to_string(root.join(OWNER_MARKER)).map_err(|e| e.to_string())?;
    Ok(raw.trim().to_string())
}

/// P40: recovers a committed V1 handle only through a protected bootstrap
/// under a real shared reader guard; no lock-free handle is constructed.
fn protected_handle(
    root: &Path,
    store: &str,
    owner: &str,
) -> Result<LocalDurableTransactionStore, String> {
    let pid = std::process::id();
    let record = ReaderLockRecord::new(
        store,
        owner,
        &format!("p36-child-run-{pid}"),
        &format!("p36-child-scope-{pid}"),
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

/// Deterministic genesis request shared by every p36 child invocation for one
/// store. It must not depend on the pid so a restarted process derives the
/// identical request identity and can re-resolve its authority (P43).
fn child_request(store: &str, owner: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p36-namespace-{store}"),
        store_identity: store.to_string(),
        owner_identity: owner.to_string(),
        test_run_id: format!("p36-child-{store}"),
        initial_epoch: 1,
        canonical_material: format!("p36-child-genesis-{store}"),
    }
}

fn genesis_writer_record(store: &str, owner: &str) -> WriterLockRecord {
    let run = format!("p36-genesis-{store}");
    WriterLockRecord::new(
        &run,
        SUPERVISOR,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid genesis writer record")
}

/// P43 commit preparation: a pointer-less sandbox first receives a real
/// genesis publication; then the sealed store authority is resolved from live
/// evidence and the V1 handle recovered through the protected bootstrap. A
/// legacy/non-genesis sandbox fails closed here instead of admitting a write.
fn authorized_handle(
    root: &Path,
    store: &str,
    owner: &str,
) -> Result<(LocalDurableTransactionStore, VerifiedLocalStoreAuthority), String> {
    let request = child_request(store, owner);
    if !root.join("commit.pointer").exists() {
        let admission = admit_fresh_genesis(root, &request, genesis_writer_record(store, owner))
            .map_err(|error| error.code().to_string())?;
        admission
            .publish(None)
            .map_err(|error| error.code().to_string())?;
    }
    let authority =
        resolve_local_store_authority(root, &request).map_err(|error| error.code().to_string())?;
    let handle = protected_handle(root, store, owner)?;
    Ok((handle, authority))
}

fn guard(root: &Path, store: &str, owner: &str, fence: u64) -> LocalKernelWriterGuard {
    let run = format!("p36-child-{}-{}", store, std::process::id());
    let record = WriterLockRecord::new(
        &run,
        SUPERVISOR,
        store,
        owner,
        &format!("{run}-start"),
        LocalWriterEpoch::from_u64(fence),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer lock record");
    LocalKernelWriterGuard::acquire(root, record).expect("child guard acquisition")
}

fn parse_expected(token: &str) -> Option<u64> {
    match token {
        "none" => None,
        value => Some(value.parse().expect("expected revision number or none")),
    }
}

fn run_commit(args: &[String], wait_after_publish: bool) -> ExitCode {
    let [root, store, owner, fence, tx, label, expected, authority] = args else {
        eprintln!("P36_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let fence: u64 = fence.parse().expect("fence number");
    let authority_revision: u64 = authority.parse().expect("authority revision number");
    let root_path = Path::new(root);
    let (mut handle, store_authority) = match authorized_handle(root_path, store, owner) {
        Ok(pair) => pair,
        Err(code) => {
            println!("P36_ERROR code={code}");
            return ExitCode::from(1);
        }
    };
    let kernel_guard = guard(root_path, store, owner, fence);
    let state = empty_state(label);
    match handle.commit_with_local_store_authority(
        &store_authority,
        &kernel_guard,
        &state,
        tx,
        parse_expected(expected),
        authority_revision,
    ) {
        Ok(receipt) => {
            println!(
                "P36_COMMIT outcome={} gen={} rev={} receipt={} ack={}",
                receipt.outcome.as_str(),
                receipt.generation,
                receipt.state_revision,
                receipt.receipt_identity,
                receipt.ack_stage
            );
            if wait_after_publish {
                println!("P36_PUBLISHED");
                let mut buffer = Vec::new();
                let _ = std::io::stdin().lock().read_to_end(&mut buffer);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P36_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_head(args: &[String]) -> ExitCode {
    let [root, store] = args else {
        eprintln!("P36_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    // P40: head inspection is authority-free static classification; it emits
    // the historical DURABLE_* verdict tokens without reconstructing a handle.
    match classify_v1_static(Path::new(root), store) {
        Ok(observation) => {
            println!(
                "P36_HEAD verdict={} gen={} rev={}",
                observation.verdict,
                observation
                    .generation
                    .map_or_else(|| "-".to_string(), |v| v.to_string()),
                observation
                    .state_revision
                    .map_or_else(|| "-".to_string(), |v| v.to_string())
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("P36_ERROR code={}", error.code());
            ExitCode::from(1)
        }
    }
}

fn run_query(args: &[String]) -> ExitCode {
    let [root, store, tx] = args else {
        eprintln!("P36_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    // The query needs a real handle, so it takes the protected path. The owner
    // is recovered from the sandbox marker because this subcommand gets none.
    let Ok(owner) = read_owner(Path::new(root)) else {
        println!("P36_ERROR code=RQV-007");
        return ExitCode::from(1);
    };
    let Ok(handle) = protected_handle(Path::new(root), store, &owner)
        .inspect_err(|code| println!("P36_ERROR code={code}"))
    else {
        return ExitCode::from(1);
    };
    match handle.query_transaction(tx) {
        DurableTransactionQuery::Found(entry) => {
            println!(
                "P36_QUERY verdict=FOUND gen={} rev={} receipt={} ack={}",
                entry.commit_generation(),
                entry.commit_revision(),
                entry.receipt_identity(),
                entry.ack_stage()
            );
        }
        DurableTransactionQuery::HistoryUnknown => {
            println!("P36_QUERY verdict=HISTORY_UNKNOWN");
        }
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Vec<String> = arguments.collect();
    match command.as_str() {
        "head" => run_head(&args),
        "commit" => run_commit(&args, false),
        "commit-wait" => run_commit(&args, true),
        "query" => run_query(&args),
        _ => {
            eprintln!("P36_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
