//! FE-02 (negative): an external release dependent can no longer NAME the V1
//! historical fixture writer. Expected diagnostic: E0599 on this file's own
//! span (method not found on the public durable transaction store type).

fn main() {
    let _ =
        af_audit_runtime::durable::LocalDurableTransactionStore::publish_historical_v1_fixture;
}
