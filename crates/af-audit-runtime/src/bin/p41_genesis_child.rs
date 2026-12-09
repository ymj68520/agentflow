//! P41 supervised genesis child (AF-PHASE-P41-EXECUTION@1 §11).
//!
//! A small, line-oriented independent process used by the cross-process
//! genesis and controlled-termination tests. Every subcommand opens its own
//! handles through the same public surface a restarted initializer would use
//! and prints deterministic `P41_*` lines. It never sleeps, polls or touches
//! paths outside the sandbox handed to it, and holds no production authority.
//!
//! Subcommands:
//! - `initialize <root> <run>`
//! - `replay <root> <run>`
//! - `inspect <root> <run>`
//! - `admit <root> <run>`
//! - `fault <root> <run> <BARRIER>`
//! - `hold-lock <root> <run>` (interactive stdin session; SIGKILL target)

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{
    GenesisError, GenesisFaultPoint, GenesisLockGuard, GenesisRequest, admit_fresh_genesis,
    classify_genesis_state, initialize_store_genesis, replay_genesis,
};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

const STORE: &str = "p41-store";
const OWNER: &str = "p41-owner";
const SUPERVISOR: &str = "p41-supervisor";

fn say(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn request(run: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p41-namespace-{run}"),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: run.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{run}|empty-genesis-state"),
    }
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

fn fault_from_token(token: &str) -> Option<GenesisFaultPoint> {
    use GenesisFaultPoint as F;
    Some(match token {
        "BEFORE_SANDBOX_ADMISSION" => F::BeforeSandboxAdmission,
        "AFTER_SANDBOX_ADMISSION" => F::AfterSandboxAdmission,
        "BEFORE_LOCK_OBJECT_CREATION" => F::BeforeLockObjectCreation,
        "AFTER_LOCK_OBJECT_CREATION" => F::AfterLockObjectCreation,
        "BEFORE_KERNEL_LOCK_ACQUISITION" => F::BeforeKernelLockAcquisition,
        "AFTER_KERNEL_LOCK_ACQUISITION" => F::AfterKernelLockAcquisition,
        "BEFORE_OWNER_IDENTITY_BINDING" => F::BeforeOwnerIdentityBinding,
        "AFTER_OWNER_IDENTITY_BINDING" => F::AfterOwnerIdentityBinding,
        "BEFORE_GENESIS_CANDIDATE_ENCODING" => F::BeforeGenesisCandidateEncoding,
        "AFTER_GENESIS_CANDIDATE_ENCODING" => F::AfterGenesisCandidateEncoding,
        "BEFORE_TEMPORARY_FILE_WRITE" => F::BeforeTemporaryFileWrite,
        "DURING_TEMPORARY_FILE_WRITE" => F::DuringTemporaryFileWrite,
        "BEFORE_FILE_SYNC" => F::BeforeFileSync,
        "FILE_SYNC_FAILURE" => F::FileSyncFailure,
        "BEFORE_GENERATION_PUBLICATION" => F::BeforeGenerationPublication,
        "AFTER_GENERATION_PUBLICATION" => F::AfterGenerationPublication,
        "BEFORE_POINTER_PUBLICATION" => F::BeforePointerPublication,
        "AFTER_POINTER_PUBLICATION" => F::AfterPointerPublication,
        "BEFORE_FINAL_DIRECTORY_SYNC" => F::BeforeFinalDirectorySync,
        "AFTER_SYNC_BEFORE_GENESIS_ACK" => F::AfterSyncBeforeGenesisAck,
        _ => return None,
    })
}

fn run_initialize(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match admit_fresh_genesis(Path::new(root), &request(run), writer_record(run)) {
        Ok(admission) => match admission.publish(None) {
            Ok(receipt) => {
                say(&format!(
                    "P41_GENESIS genesis={} request={} gen={} lock_ino={}",
                    receipt.genesis_identity(),
                    receipt.request_identity(),
                    receipt.generation(),
                    receipt.lock_inode()
                ));
                ExitCode::SUCCESS
            }
            Err(error) => {
                say(&format!("P41_ERROR code={}", error.code()));
                ExitCode::from(1)
            }
        },
        Err(error) => {
            say(&format!("P41_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_replay(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match replay_genesis(Path::new(root), &request(run)) {
        Ok(outcome) => {
            let receipt = outcome.receipt.expect("idempotent receipt");
            say(&format!(
                "P41_REPLAY verdict={} genesis={} gen={}",
                outcome.verdict,
                receipt.genesis_identity(),
                receipt.generation()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P41_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_inspect(args: &[String]) -> ExitCode {
    let [root, _run] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match classify_genesis_state(Path::new(root), OWNER) {
        Ok(state) => {
            say(&format!(
                "P41_STATE phase={} fresh={} pointer={:?} lock={} gens={} candidates={}",
                state.phase.as_str(),
                state.permits_fresh_genesis(),
                state.materials.pointer_generation,
                state.materials.lock_present,
                state.materials.generation_files,
                state.materials.candidate_files
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P41_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_admit(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match admit_fresh_genesis(Path::new(root), &request(run), writer_record(run)) {
        Ok(admission) => {
            say(&format!(
                "P41_ADMIT establishment={} lock_ino={}",
                admission.lock_establishment().as_str(),
                admission.lock_identity().inode()
            ));
            let _ = admission.release();
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P41_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_fault(args: &[String]) -> ExitCode {
    let [root, run, barrier] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let Some(fault) = fault_from_token(barrier) else {
        say("P41_ERROR code=USAGE barrier");
        return ExitCode::from(2);
    };
    let outcome = initialize_store_genesis(
        Path::new(root),
        &request(run),
        writer_record(run),
        Some(fault),
    );
    let code = outcome
        .result
        .as_ref()
        .map_or_else(GenesisError::code, |_| "OK");
    say(&format!(
        "P41_FAULT barrier={} reached={} result={} fresh={} pointer={}",
        barrier,
        outcome.reached_phase,
        code,
        outcome.after.is_genuinely_fresh(),
        outcome.after.pointer_generation.is_some()
    ));
    // A modeled fault is an expected observation, not a process failure.
    ExitCode::SUCCESS
}

fn run_hold_lock(args: &[String]) -> ExitCode {
    let [root, run] = args else {
        say("P41_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    let guard = match GenesisLockGuard::establish(Path::new(root), writer_record(run)) {
        Ok(guard) => guard,
        Err(error) => {
            say(&format!("P41_ERROR code={}", error.code()));
            return ExitCode::from(1);
        }
    };
    say(&format!(
        "P41_PHASE LOCK_HELD ino={}",
        guard.identity().inode()
    ));
    let stdin = std::io::stdin();
    let mut lines = BufReader::new(stdin.lock()).lines();
    while let Some(Ok(line)) = lines.next() {
        match line.split_whitespace().next() {
            Some("QUIT") | None => {
                say("P41_BYE");
                break;
            }
            Some("STATUS") => say("P41_STATUS held=true"),
            Some(other) => say(&format!("P41_ERROR code=USAGE command={other}")),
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
        "initialize" => run_initialize(&args),
        "replay" => run_replay(&args),
        "inspect" => run_inspect(&args),
        "admit" => run_admit(&args),
        "fault" => run_fault(&args),
        "hold-lock" => run_hold_lock(&args),
        _ => {
            say("P41_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
