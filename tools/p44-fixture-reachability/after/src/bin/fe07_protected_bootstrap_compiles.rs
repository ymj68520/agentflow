//! FE-07 (positive control): the legitimate protected bootstrap entry stays
//! reachable and compiles for an ordinary release dependent. This rules out
//! whole-crate compile failure as a source of false negative evidence.

use af_audit_runtime::durable::{BootstrapLockMode, protected_bootstrap};
use af_audit_runtime::kernel_reader::ReaderLockRecord;

fn main() {
    let record = ReaderLockRecord::new(
        "p44-fe07-store",
        "p44-fe07-owner",
        "p44-fe07-run",
        "p44-fe07-reader",
        std::process::id(),
    )
    .expect("valid reader record");
    // A nonexistent root is an ordinary runtime Err, never a compile error.
    let outcome = protected_bootstrap(
        std::path::PathBuf::from("target/p44-fe07-no-store"),
        record,
        BootstrapLockMode::ReadOnlyExisting,
    );
    assert!(outcome.is_err());
    println!("P44_FE07_PROTECTED_BOOTSTRAP_API_COMPILES");
}
