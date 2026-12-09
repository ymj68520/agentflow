//! P34 dedicated supervised crash-test child (spec §3.2/§5).
//!
//! This binary exists only for the controlled crash experiment. The
//! supervisor spawns it with an explicit run identity; it self-verifies its
//! executable and sandbox, parks at deterministic phase barriers, and never
//! accepts an arbitrary program, PID or directory. It performs no production
//! work and emits no production witness, admission or provider outcome.

use af_audit_runtime::durable::crash::run_child;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match run_child(&argv) {
        Ok(()) => {}
        Err(violation) => {
            // Modeled violations are reported on the supervision protocol and
            // yield a non-zero status so the supervisor cannot mistake them
            // for a successful run.
            eprintln!("P34_CHILD_ERROR {} {}", violation.code(), violation.kind());
            std::process::exit(2);
        }
    }
}
