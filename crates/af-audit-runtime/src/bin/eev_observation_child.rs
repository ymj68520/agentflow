//! Test-only observation child for evidence-epoch publication.
//!
//! Fixed role `observe` prints a deterministic stdout/stderr pair and exits 0.
//! Any other role exits 2. This binary is not a shell and does not touch paths
//! outside its own standard streams.

fn main() {
    let mut args = std::env::args().skip(1);
    let role = args.next().unwrap_or_default();
    let scenario = args.next().unwrap_or_default();
    let input = args.next().unwrap_or_default();
    if role != "observe" || scenario.is_empty() || input.is_empty() {
        eprintln!("EEV_CHILD_REJECT role={role}");
        std::process::exit(2);
    }
    println!("EEV_CHILD scenario={scenario} input={input} code=OK");
    eprintln!("EEV_CHILD_STDERR scenario={scenario}");
}
