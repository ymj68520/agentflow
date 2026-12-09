//! FE-10 (positive compile, negative runtime): the retired guard-only legacy
//! commit entries stay publicly NAMEABLE (source compatibility preserved)
//! but fail closed at runtime with GAV-001/GAV-002 and perform zero I/O. The
//! compile-time contract is that these symbols still resolve; the runtime
//! rejection is proven separately in the WA harness.

fn main() {
    let v1 =
        af_audit_runtime::durable::LocalDurableTransactionStore::commit_idempotent_with_kernel_guard;
    let v0 =
        af_audit_runtime::durable::LocalFileTransactionStorePrototype::commit_with_kernel_guard;
    let _ = (v1, v0);
    println!("P44_FE10_LEGACY_COMMIT_ENTRIES_STAY_NAMEABLE_BUT_CLOSED");
}
