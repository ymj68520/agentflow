//! FE-11 (negative): the test-only fixture helpers cannot escape through a
//! re-export of the release library. This crate has no testkit dependency,
//! so naming the testkit crate, or a purported testkit module inside
//! af-audit-runtime, must fail at resolution on this file's own span
//! (E0433 under rustc 1.96; E0432 on older toolchains). The
//! af-audit-runtime dependency itself resolves normally, so this is not an
//! environmental failure.

fn main() {
    let _v0 = af_audit_runtime_testkit::publish_historical_v0_fixture;
    let _v1 = af_audit_runtime_testkit::publish_historical_v1_fixture;
}
