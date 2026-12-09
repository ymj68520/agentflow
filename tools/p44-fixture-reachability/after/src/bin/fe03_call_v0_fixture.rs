//! FE-03 (negative): an external release dependent can no longer CALL the V0
//! historical fixture writer to mutate a sandbox. Expected diagnostic: E0599
//! on this file's own span.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};

fn business_state() -> ProtectedAppendState {
    let key = AuditStreamKey::new("p44-fe03", "fixture", "legacy").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn main() {
    let root = std::path::PathBuf::from("target/p44-fe03-never-created");
    let _ = af_audit_runtime::durable::LocalFileTransactionStorePrototype::publish_historical_v0_fixture(
        root,
        "p44-fe03-store".to_string(),
        "p44-fe03-owner".to_string(),
        &business_state(),
        "tx-fe03",
    );
}
