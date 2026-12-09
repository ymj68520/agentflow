//! P34 dedicated crash child entry point (spec §3.2/§5).
//!
//! This library function is the entire body of the `p34-crash-child` binary.
//! The child self-verifies its executable and sandbox ownership, speaks the
//! line protocol on stdin/stdout, and performs only TEST_ONLY work inside the
//! admitted sandbox. It never accepts an arbitrary PID, program or directory.

use crate::durable::classify_v0_static;
use crate::kernel_writer::LocalKernelWriterGuard;
use crate::lcr::LocalCrashRecoveryViolation as LCR;
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufReader, Write};
use std::path::PathBuf;

use super::barrier::{CrashPhase, NoBarrier, ProcessBarrier};
use super::cleanup::classify_sandbox_artifacts;
use super::identity::{CrashChildRole, CrashExperimentRunIdentity};
use super::store::BarrierControlledTransactionStore;
use super::test_model::build_test_model_state;
use super::writer::{LocalSingleWriterGuard, LocalWriterEpoch, WriterLockRecord};

/// Parsed child arguments.
struct ChildArgs {
    role: CrashChildRole,
    sandbox: PathBuf,
    run: String,
    store: String,
    supervisor: String,
    exe: String,
    barrier: Option<CrashPhase>,
    tx: String,
    owner: String,
    reopen: bool,
}

fn parse_args(argv: &[String]) -> Result<ChildArgs, LCR> {
    let mut map: BTreeMap<&str, &str> = BTreeMap::new();
    let mut reopen = false;
    let mut iter = argv.iter();
    while let Some(flag) = iter.next() {
        let Some(key) = flag.strip_prefix("--") else {
            return Err(LCR::ChildProtocolMalformed);
        };
        if key == "reopen" {
            reopen = true;
            continue;
        }
        let value = iter.next().ok_or(LCR::ChildProtocolMalformed)?;
        if map.insert(key, value.as_str()).is_some() {
            return Err(LCR::ChildProtocolMalformed);
        }
    }
    let require = |key: &'static str| map.get(key).copied().ok_or(LCR::ChildProtocolMalformed);
    let role = CrashChildRole::from_str_token(require("role")?)?;
    // Only writer children carry a barrier; recovery children omit it.
    let barrier = match map.get("barrier").copied() {
        None | Some("none") => None,
        Some(token) => Some(CrashPhase::from_str_token(token)?),
    };
    Ok(ChildArgs {
        role,
        sandbox: PathBuf::from(require("sandbox")?),
        run: require("run")?.to_string(),
        store: require("store")?.to_string(),
        supervisor: require("supervisor")?.to_string(),
        exe: require("exe")?.to_string(),
        barrier,
        tx: require("tx").unwrap_or("p34-tx").to_string(),
        owner: require("owner")?.to_string(),
        reopen,
    })
}

fn emit_result(fields: &[(&str, String)]) {
    let mut stdout = std::io::stdout().lock();
    let payload = fields
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(stdout, "RESULT {payload}");
    let _ = stdout.flush();
}

fn verify_executable(expected: &str) -> Result<(), LCR> {
    let current = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| LCR::CrashChildExecutableUnknown)?;
    let expected = fs::canonicalize(expected).map_err(|_| LCR::CrashChildExecutableUnknown)?;
    if current != expected {
        return Err(LCR::CrashChildExecutableUnknown);
    }
    Ok(())
}

fn run_writer(args: &ChildArgs, identity: &CrashExperimentRunIdentity) -> Result<(), LCR> {
    let sandbox = fs::canonicalize(&args.sandbox).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
    // Store admission creates and binds the owner marker on a fresh sandbox;
    // a reopened writer seeds generation from the committed pointer.
    let mut store = if args.reopen {
        BarrierControlledTransactionStore::reopen(
            sandbox.clone(),
            args.store.clone(),
            args.owner.clone(),
            0,
        )?
    } else {
        BarrierControlledTransactionStore::admit(
            sandbox.clone(),
            args.store.clone(),
            args.owner.clone(),
            0,
        )?
    };
    let marker = sandbox.join(super::store::CRASH_OWNER_MARKER);
    let marker_owner = fs::read_to_string(&marker).map_err(|_| LCR::CleanupUnknownOwnerRejected)?;
    if marker_owner.trim() != args.owner {
        return Err(LCR::CleanupUnknownOwnerRejected);
    }

    let record = WriterLockRecord::new(
        &args.run,
        &args.supervisor,
        &args.store,
        &args.owner,
        identity.start_token(),
        LocalWriterEpoch::initial(),
        std::process::id(),
        args.role.as_str(),
    )?;
    let guard = LocalSingleWriterGuard::acquire(&sandbox, record)?;
    // P35: hold an advisory kernel flock on the same lock object for the whole
    // commit. Declared after the record guard so it drops (unlocks) first; the
    // record guard then unlinks the metadata file.
    let kernel_guard = LocalKernelWriterGuard::acquire(&sandbox, guard.record().clone())
        .map_err(|_| LCR::WriterLockHeld)?;

    let state = build_test_model_state(&format!("p34-{}", args.run), &args.run)
        .map_err(|_| LCR::CrashAdmissionBlocked)?;

    let mut stdout = std::io::stdout().lock();
    writeln!(
        stdout,
        "READY {} {}",
        args.role.as_str(),
        identity.start_token()
    )
    .map_err(|_| LCR::ChildProtocolMalformed)?;
    stdout.flush().map_err(|_| LCR::ChildProtocolMalformed)?;
    drop(stdout);

    let run: Result<super::store::CrashCommitReceipt, String> = if args.barrier.is_none() {
        let mut controller = NoBarrier;
        store
            .commit_barriered(
                &state,
                &args.tx,
                &guard,
                &kernel_guard,
                None,
                &mut controller,
            )
            .map_err(|error| error.code().to_string())
    } else {
        let stdin = std::io::stdin().lock();
        let mut reader = BufReader::new(stdin);
        let mut out = std::io::stdout().lock();
        let mut controller =
            ProcessBarrier::new(identity.start_token(), args.barrier, &mut out, &mut reader);
        store
            .commit_barriered(
                &state,
                &args.tx,
                &guard,
                &kernel_guard,
                None,
                &mut controller,
            )
            .map_err(|error| error.code().to_string())
    };

    match run {
        Ok(receipt) => {
            emit_result(&[
                ("verdict", "OK".to_string()),
                ("generation", receipt.receipt.generation.to_string()),
                ("ack", receipt.receipt.ack_stage.as_str().to_string()),
                ("lock", "held".to_string()),
            ]);
            guard.release()?;
            Ok(())
        }
        Err(code) => {
            emit_result(&[
                ("verdict", "ERROR".to_string()),
                ("diagnostic", code.clone()),
            ]);
            // The guard Drop releases the owned lock on the way out.
            Ok(())
        }
    }
}

fn run_recovery(args: &ChildArgs) -> Result<(), LCR> {
    let sandbox = fs::canonicalize(&args.sandbox).map_err(|_| LCR::CrashSandboxRootNotApproved)?;
    // P40: crash supervision performs authority-free static classification;
    // it never reconstructs protected state or a write handle lock-free.
    let observation =
        classify_v0_static(sandbox.clone(), &args.store).map_err(|_| LCR::CrashAdmissionBlocked)?;
    let artifacts = classify_sandbox_artifacts(&sandbox)?;
    let diagnostic = observation
        .diagnostic
        .map_or_else(|| "none".to_string(), std::string::ToString::to_string);
    let verdict = observation.verdict.to_string();
    emit_result(&[
        ("verdict", verdict),
        ("diagnostic", diagnostic),
        (
            "generation",
            observation
                .generation
                .map_or_else(|| "none".to_string(), |value| value.to_string()),
        ),
        ("pointer", artifacts.pointer_present.to_string()),
        ("orphan_gen", artifacts.orphan_generations.len().to_string()),
        ("orphan_tmp", artifacts.orphan_temps.len().to_string()),
        ("lock", artifacts.writer_lock_present.to_string()),
    ]);
    Ok(())
}

/// Child body invoked by the dedicated `p34-crash-child` binary.
///
/// # Errors
/// Any LCR condition from self-verification, supervision or commit.
pub fn run_child(argv: &[String]) -> Result<(), LCR> {
    let parsed = parse_args(argv)?;
    verify_executable(&parsed.exe)?;
    let identity = CrashExperimentRunIdentity::new(
        &parsed.run,
        parsed.role,
        &parsed.store,
        &format!("sandbox-{}", parsed.run),
        &parsed.supervisor,
        &parsed.exe,
    )?;
    match parsed.role {
        CrashChildRole::Writer => run_writer(&parsed, &identity),
        CrashChildRole::Recovery => run_recovery(&parsed),
    }
}
