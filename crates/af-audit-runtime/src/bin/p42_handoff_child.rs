//! P42 supervised genesis-handoff child (AF-PHASE-P42-EXECUTION@1 §11).
//!
//! A small line-oriented independent process used by the cross-process
//! genesis → commit → recovery → GC → replay tests. Every subcommand opens its
//! own handles through the same public surface a restarted process would use
//! and prints deterministic `P42_*` lines. It never sleeps, polls or touches
//! paths outside the sandbox handed to it, and holds no production authority.
//!
//! Subcommands:
//! - `genesis <root> <run>`
//! - `handoff <root> <run>`
//! - `commit <root> <run> <tx> <label>`
//! - `reopen <root> <run>`
//! - `gc <root> <run>`
//! - `replay-genesis <root> <run>`
//! - `replay-tx <root> <run> <tx>`
//! - `inspect <root> <run>`
//! - `resume <root> <run>`
//! - `legacy-v1 <root> <run> <tx>`
//! - `wrong-handoff <root> <run> <material>`
//! - `hold-lock <root> <run>` (interactive stdin session; SIGKILL target)

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{
    GenesisRequest, classify_partial_resolution, commit_first_ordinary_transaction, forward_resume,
    guard_plan_for_genesis, replay_genesis_lineage, verify_genesis_handoff,
};
use af_audit_runtime::durable::{
    DurableTransactionQuery, LocalDurableTransactionStore, LocalHistoryMaintenance,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

const STORE: &str = "p42-store";
const OWNER: &str = "p42-owner";
const SUPERVISOR: &str = "p42-supervisor";

fn say(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn request(run: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p42-namespace-{run}"),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: run.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{run}|empty-genesis-state"),
    }
}

fn request_with_material(run: &str, material: &str) -> GenesisRequest {
    let mut req = request(run);
    req.canonical_material = material.to_string();
    req
}

fn writer_record(run: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer record")
}

fn business_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p42-child", label, "retain-standard")
        .expect("valid stream key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn run_genesis(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let admission = match af_audit_runtime::durable::genesis::admit_fresh_genesis(
        Path::new(root),
        &request(run),
        writer_record(run),
    ) {
        Ok(admission) => admission,
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    match admission.publish(None) {
        Ok(receipt) => {
            say(&format!(
                "P42_GENESIS genesis={} request={} gen={} lock_ino={}",
                receipt.genesis_identity(),
                receipt.request_identity(),
                receipt.generation(),
                receipt.lock_inode()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_handoff(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match verify_genesis_handoff(Path::new(root), &request(run)) {
        Ok(handoff) => {
            say(&format!(
                "P42_HANDOFF store={} genesis={} lock_ino={} head={}",
                handoff.store_identity(),
                handoff.genesis_identity(),
                handoff.lock_inode(),
                handoff.head_generation()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_commit(args: &[String]) -> ExitCode {
    let [root, run, tx, label] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let mut handoff = match verify_genesis_handoff(Path::new(root), &request(run)) {
        Ok(handoff) => handoff,
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    match commit_first_ordinary_transaction(
        &mut handoff,
        writer_record(run),
        &business_state(label),
        tx,
        None,
        1,
    ) {
        Ok(receipt) => {
            say(&format!(
                "P42_COMMIT tx={} gen={} rev={} outcome={} second_genesis={} genesis={}",
                receipt.business_receipt.transaction_identity,
                receipt.business_receipt.generation,
                receipt.business_receipt.state_revision,
                receipt.business_receipt.outcome.as_str(),
                receipt.second_genesis_minted,
                receipt.genesis_identity
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_reopen(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match verify_genesis_handoff(Path::new(root), &request(run)) {
        Ok(handoff) => {
            say(&format!(
                "P42_REOPEN head={} genesis={} indexed={}",
                handoff.head_generation(),
                handoff.genesis_identity(),
                handoff.live_store().indexed_transactions()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_gc(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let guard = LocalKernelWriterGuard::acquire(Path::new(root), writer_record(run))
        .expect("handoff child guard acquired");
    let mut engine =
        match LocalHistoryMaintenance::admit(Path::new(root), STORE.to_string(), OWNER.to_string())
        {
            Ok(engine) => engine,
            Err(error) => {
                say(&format!("P42_ERROR code={}", error.code()));
                return ExitCode::from(1);
            }
        };
    let plan = match engine.plan(&guard, &BTreeSet::new()) {
        Ok(plan) => guard_plan_for_genesis(&plan),
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    let gen1_retained = plan
        .eligible_paths()
        .iter()
        .all(|path| path != "generations/gen-1.snap");
    match engine.execute(&guard, &plan, &BTreeSet::new()) {
        Ok(report) => {
            say(&format!(
                "P42_GC removed={} failed={} gen1_retained={} head={}",
                report.removed().len(),
                report.failed().len(),
                gen1_retained,
                report.head_generation()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_replay_genesis(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match replay_genesis_lineage(Path::new(root), &request(run)) {
        Ok(query) => {
            say(&format!(
                "P42_GENESIS_REPLAY verdict={} genesis={} gen={}",
                query.verdict,
                query.receipt.genesis_identity(),
                query.receipt.generation()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_replay_tx(args: &[String]) -> ExitCode {
    let [root, run, tx] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let handoff = match verify_genesis_handoff(Path::new(root), &request(run)) {
        Ok(handoff) => handoff,
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    match handoff.live_store().query_transaction(tx) {
        DurableTransactionQuery::Found(entry) => {
            say(&format!(
                "P42_TX_REPLAY verdict=FOUND gen={} rev={}",
                entry.commit_generation(),
                entry.commit_revision()
            ));
        }
        DurableTransactionQuery::HistoryUnknown => {
            say("P42_TX_REPLAY verdict=HISTORY_UNKNOWN");
        }
    }
    ExitCode::SUCCESS
}

fn run_inspect(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match classify_partial_resolution(Path::new(root), &request(run)) {
        Ok(resolution) => {
            say(&format!(
                "P42_RESOLUTION verdict={} permits={} diagnostic={}",
                resolution.verdict.as_str(),
                resolution.permits_forward_resume,
                resolution.diagnostic.map_or("none", |ghv| ghv.code())
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_resume(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match forward_resume(Path::new(root), &request(run)) {
        Ok(query) => {
            say(&format!(
                "P42_RESUME verdict={} genesis={}",
                query.verdict,
                query.receipt.genesis_identity()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

/// P43 runtime negative at the process boundary: the legacy V1
/// `admit` + guarded commit entry now always fails closed with GAV-001 and
/// publishes no generation, so a successful run prints `P42_ERROR code=GAV-001`.
fn run_legacy_v1(args: &[String]) -> ExitCode {
    let [root, _run, tx] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let mut store = match LocalDurableTransactionStore::admit(
        Path::new(root).to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        1,
    ) {
        Ok(store) => store,
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    let guard = LocalKernelWriterGuard::acquire(Path::new(root), writer_record("legacy"))
        .expect("legacy guard acquired");
    match store.commit_idempotent_with_kernel_guard(
        &guard,
        &business_state("legacy-v1-child"),
        tx,
        None,
        1,
    ) {
        Ok(receipt) => {
            say(&format!(
                "P42_LEGACY gen={} tx={} outcome={}",
                receipt.generation,
                receipt.transaction_identity,
                receipt.outcome.as_str()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_wrong_handoff(args: &[String]) -> ExitCode {
    let [root, run, material] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match verify_genesis_handoff(Path::new(root), &request_with_material(run, material)) {
        Ok(_) => {
            say("P42_ERROR code=GHV-009");
            ExitCode::from(1)
        }
        Err(error) => {
            say(&format!("P42_ERROR code={}", error.code()));
            // A rejected handoff is the expected, successful negative result.
            ExitCode::SUCCESS
        }
    }
}

fn run_hold_lock(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P42_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let guard = LocalKernelWriterGuard::acquire(Path::new(root), writer_record(run))
        .expect("hold-lock guard acquired");
    say(&format!(
        "P42_PHASE LOCK_HELD ino={}",
        guard.identity().inode()
    ));
    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        match line.split_whitespace().next() {
            Some("QUIT") | None => {
                say("P42_BYE");
                break;
            }
            Some("STATUS") => say("P42_STATUS held=true"),
            Some(other) => say(&format!("P42_ERROR code=USAGE command={other}")),
        }
    }
    drop(guard);
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next().unwrap_or_default();
    let args: Vec<String> = arguments.collect();
    match command.as_str() {
        "genesis" => run_genesis(&args),
        "handoff" => run_handoff(&args),
        "commit" => run_commit(&args),
        "reopen" => run_reopen(&args),
        "gc" => run_gc(&args),
        "replay-genesis" => run_replay_genesis(&args),
        "replay-tx" => run_replay_tx(&args),
        "inspect" => run_inspect(&args),
        "resume" => run_resume(&args),
        "legacy-v1" => run_legacy_v1(&args),
        "wrong-handoff" => run_wrong_handoff(&args),
        "hold-lock" => run_hold_lock(&args),
        _ => {
            say("P42_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
