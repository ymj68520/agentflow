//! P44 BEFORE evidence (AF-PHASE-P44-EXECUTION@1 §4.3, MU-01/MU-02).
//!
//! This detached crate depends on `af-audit-runtime` exactly like an ordinary
//! third-party release dependent. It names AND invokes the two P43 historical
//! fixture constructors through the public API, then reports the persistent
//! files they created. Under the P43 terminal state this program compiles and
//! runs successfully, which disproves the P43 report claim that the fixture
//! constructors were "unreachable by an external release dependent". After
//! P44 isolation this same source must fail compilation with an own-span
//! method-not-found diagnostic (E0599).

use std::path::PathBuf;

use af_audit_runtime::durable::{
    DurableTransactionReceipt, LocalCommitReceipt, LocalDurableTransactionStore,
    LocalFileTransactionStorePrototype,
};
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use af_audit_runtime::consumption::PermitConsumptionLedger;

fn business_state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new(&format!("p44-before-{run}"), "fixture", "legacy").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn list_persistent_files(root: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    found.push(path.strip_prefix(root).unwrap().display().to_string());
                }
            }
        }
    }
    found.sort();
    found
}

fn plant_v0(root: PathBuf) -> LocalCommitReceipt {
    // FE-01/FE-03: name and actually call the V0 fixture from an external crate.
    LocalFileTransactionStorePrototype::publish_historical_v0_fixture(
        root,
        "p44-before-v0-store".to_string(),
        "p44-before-owner".to_string(),
        &business_state("v0"),
        "tx-p44-before-v0",
    )
    .expect("BEFORE evidence: external V0 fixture call must succeed under P43")
}

fn plant_v1(root: PathBuf) -> DurableTransactionReceipt {
    // FE-02/FE-04: name and actually call the V1 fixture from an external crate.
    LocalDurableTransactionStore::publish_historical_v1_fixture(
        root,
        "p44-before-v1-store".to_string(),
        "p44-before-owner",
        &business_state("v1"),
        "tx-p44-before-v1",
    )
    .expect("BEFORE evidence: external V1 fixture call must succeed under P43")
}

fn main() {
    let base = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: p44-fixture-before <sandbox-root>");
    let v0_root = base.join("v0");
    let v1_root = base.join("v1");
    std::fs::create_dir_all(&v0_root).unwrap();
    std::fs::create_dir_all(&v1_root).unwrap();

    let v0_receipt = plant_v0(v0_root.clone());
    let v1_receipt = plant_v1(v1_root.clone());

    println!("P44_BEFORE_V0_FIXTURE_REACHABLE gen={}", v0_receipt.generation);
    println!("P44_BEFORE_V1_FIXTURE_REACHABLE gen={}", v1_receipt.generation);
    for path in list_persistent_files(&v0_root) {
        println!("P44_BEFORE_V0_FILE {path}");
    }
    for path in list_persistent_files(&v1_root) {
        println!("P44_BEFORE_V1_FILE {path}");
    }
    println!("P44_BEFORE_POSITIVE_COMPILATION_AND_MUTATION_CONFIRMED");
}
