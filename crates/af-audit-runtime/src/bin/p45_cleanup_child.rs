//! P45 supervised cleanup-provenance child (AF-PHASE-P45-EXECUTION@1 §11).
//!
//! A small line-oriented independent process used by the cross-process
//! cleanup tests. Each invocation opens only the public durable surface over
//! the sandbox path handed to it and prints deterministic `P45_*` lines that
//! the supervisor turns into run-level observation-ledger records. It never
//! sleeps, polls or touches paths outside the sandbox, and holds no
//! production authority.
//!
//! Subcommands:
//! - `classify <root> <owner>`
//! - `cleanup <root> <owner>`
//! - `identity <path>`

use af_audit_runtime::durable::{classify_store_provenance, identity_of, safe_cleanup};
use std::io::{Write, stdout};
use std::path::Path;
use std::process::ExitCode;

fn say(line: &str) {
    let mut out = stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn run_classify(args: &[String]) -> ExitCode {
    let [root, owner] = args else {
        say("P45_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match classify_store_provenance(Path::new(root), owner) {
        Ok(report) => {
            say(&format!(
                "P45_CLASSIFY class={} cpv={} authorized={} identity_verified={} integrity_verified={}",
                report.classification().as_str(),
                report.diagnostic().code(),
                report.cleanup_authorized(),
                report.identity_verified(),
                report.integrity_verified()
            ));
            ExitCode::SUCCESS
        }
        Err(error) => {
            say(&format!("P45_ERROR code={}", error.code()));
            ExitCode::from(1)
        }
    }
}

fn run_cleanup(args: &[String]) -> ExitCode {
    let [root, owner] = args else {
        say("P45_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    match safe_cleanup(Path::new(root), owner) {
        Ok(()) => {
            say("P45_CLEANUP status=OK");
            ExitCode::SUCCESS
        }
        Err(error) => {
            // A fail-closed rejection is the expected negative result; the
            // supervisor asserts the exact CPV/DLV code and zero removals.
            say(&format!(
                "P45_CLEANUP status=REJECTED code={}",
                error.code()
            ));
            ExitCode::SUCCESS
        }
    }
}

fn run_identity(args: &[String]) -> ExitCode {
    let [path] = args else {
        say("P45_ERROR code=USAGE");
        return ExitCode::from(2);
    };
    if let Ok(identity) = identity_of(Path::new(path)) {
        say(&format!(
            "P45_IDENTITY dev={} ino={}",
            identity.device(),
            identity.inode()
        ));
        ExitCode::SUCCESS
    } else {
        say("P45_ERROR code=IDENTITY_UNAVAILABLE");
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    match command.as_str() {
        "classify" => run_classify(&rest),
        "cleanup" => run_cleanup(&rest),
        "identity" => run_identity(&rest),
        _ => {
            say("P45_ERROR code=USAGE");
            ExitCode::from(2)
        }
    }
}
