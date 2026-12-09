//! P35 dedicated kernel-lock competition child (spec §4/§5.1).
//!
//! A deliberately small, std-only independent process used by the
//! cross-process KL tests. It never links the audit runtime's lock types, so
//! its `flock` result is genuine inter-process evidence rather than an
//! in-process function call. It performs no production work and emits no
//! witness, admission or provider outcome.
//!
//! Protocol (single line in, deterministic tokens out):
//! - `probe <lock_path>`: one non-blocking `try_lock`; prints
//!   `P35_ACQUIRED` / `P35_CONTENDED` and exits.
//! - `hold <lock_path>`: acquires the exclusive lock, prints
//!   `P35_ACQUIRED`, then blocks until stdin reaches EOF (the parent closes
//!   the pipe or terminates the child); the descriptor close releases flock.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::process::ExitCode;

fn open_lock(path: &str) -> std::io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.len() != 2 {
        eprintln!("usage: p35-lock-child <probe|hold> <lock_path>");
        return ExitCode::from(2);
    }
    let command = argv[0].as_str();
    let path = argv[1].as_str();

    let file = match open_lock(path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("P35_OPEN_FAILED {error}");
            return ExitCode::from(2);
        }
    };

    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            println!("P35_CONTENDED");
            return ExitCode::SUCCESS;
        }
        Err(TryLockError::Error(error)) => {
            eprintln!("P35_LOCK_IO_ERROR {error}");
            return ExitCode::from(2);
        }
    }

    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "P35_ACQUIRED");
    let _ = stdout.flush();

    if command == "hold" {
        // Block until the parent closes stdin or this process is terminated.
        // The held File (and thus the flock) stays alive across the wait.
        let mut sink = [0u8; 16];
        let mut stdin = std::io::stdin();
        while matches!(stdin.read(&mut sink), Ok(n) if n > 0) {}
    }
    ExitCode::SUCCESS
}
