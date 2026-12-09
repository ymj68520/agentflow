//! FE-09 (negative): the crate-private locked V1 write algorithm cannot be
//! named externally, so no internal write primitive can bypass the sealed
//! authority entry. Expected diagnostic: E0624 on this file's own span.

fn main() {
    let _ = af_audit_runtime::durable::LocalDurableTransactionStore::commit_idempotent_locked;
}
