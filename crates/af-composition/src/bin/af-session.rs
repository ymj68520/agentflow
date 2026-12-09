//! Long-lived stdio session runtime.
//!
//! Reads one JSON request envelope per stdin line and writes one JSON
//! response envelope per stdout line. The process owns the
//! [`SessionManager`], so runs, journals, budgets and the experimental
//! memory stay alive across requests until EOF or a `shutdown` op.
//!
//! This is an experimental local tool: no network listener, no filesystem
//! path inputs, no provider and no shell entry point. The line cap is a
//! bounded-memory guard, not a protocol limit.

use af_composition::{SESSION_PROTOCOL, SESSION_PROTOCOL_VERSION, SessionManager};
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

/// Maximum accepted request line (8 MiB). A longer line is refused.
const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;

fn main() -> ExitCode {
    let mut manager = match SessionManager::load() {
        Ok(manager) => manager,
        Err(error) => {
            eprintln!("session manager failed to load: {error}");
            return ExitCode::from(1);
        }
    };
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let stdout = io::stdout();
    let mut writer = stdout.lock();
    let mut line = String::new();
    let mut exit_code = ExitCode::SUCCESS;
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("stdin read failed: {error}");
                exit_code = ExitCode::from(1);
                break;
            }
        }
        if line.bytes().all(|byte| byte.is_ascii_whitespace()) {
            continue;
        }
        if line.len() > MAX_LINE_BYTES {
            let response = envelope_error("", "request_too_large", "request line exceeds 8 MiB");
            write_response(&mut writer, &response);
            continue;
        }
        let response = match serde_json::from_str::<serde_json::Value>(line.trim_end()) {
            Ok(request) => {
                let should_shutdown = request
                    .get("op")
                    .and_then(|op| op.as_str())
                    .is_some_and(|op| op == "shutdown");
                let response = manager.dispatch(&request);
                if should_shutdown {
                    write_response(&mut writer, &response);
                    return exit_code;
                }
                response
            }
            Err(error) => envelope_error(
                "",
                "request_json_rejected",
                &format!("request is not valid JSON: {error}"),
            ),
        };
        write_response(&mut writer, &response);
    }
    manager.shutdown();
    exit_code
}

fn write_response(writer: &mut impl Write, response: &serde_json::Value) {
    let serialized = serde_json::to_string(response).expect("response serializes");
    if writeln!(writer, "{serialized}").is_err() {
        // The consumer closed the pipe; stop quietly.
        std::process::exit(0);
    }
    let _ = writer.flush();
}

fn envelope_error(request_id: &str, code: &str, message: &str) -> serde_json::Value {
    serde_json::json!({
        "request_id": request_id,
        "ok": false,
        "error": {"code": code, "message": message},
        "protocol": SESSION_PROTOCOL,
        "protocol_version": SESSION_PROTOCOL_VERSION,
    })
}
