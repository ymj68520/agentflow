//! FE-01 (negative): an external release dependent can no longer NAME the V0
//! historical fixture writer. Expected diagnostic: E0599 on this file's own
//! span (method not found on the public store type).

fn main() {
    let _ =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::publish_historical_v0_fixture;
}
