//! Static surface constraints: the effect runtime is INTERNAL/NON-WIRE —
//! fake services only, no serde on internal security types beyond the
//! frozen static crates, no I/O/wall clock, no new digest domain, no real
//! credentials, no production policy engine, and the P3 publish gate is
//! untouched.

use std::path::Path;

fn src_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read_source() -> String {
    let mut out = String::new();
    for entry in std::fs::read_dir(src_dir()).expect("src dir").flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push_str(&std::fs::read_to_string(&path).unwrap());
            out.push('\n');
        }
    }
    out
}

fn strip_comments(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn module(name: &str) -> String {
    std::fs::read_to_string(src_dir().join(name)).expect("module")
}

fn manifest() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap()
}

#[test]
fn internal_non_wire_marker_declared() {
    let lib = module("lib.rs");
    for marker in [
        "INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED",
        "No real external effects",
        "No real credentials",
        "No new digest domain",
        "StartPermit is necessary but not sufficient",
        "PolicyDecision ≠ EffectGrant ≠ EffectReceipt",
    ] {
        assert!(lib.contains(marker), "missing marker {marker}");
    }
}

#[test]
fn no_new_digest_domain_or_hashv1() {
    let source = strip_comments(&read_source());
    for banned in ["DigestDomain", "hash_v1", "plan-core", "lock-graph"] {
        assert!(!source.contains(banned), "banned digest token: {banned}");
    }
    assert!(
        source.contains("internal_sha2"),
        "internal digests reuse the P5 plain-SHA-256 helper"
    );
}

#[test]
fn no_io_or_wall_clock() {
    let source = strip_comments(&read_source());
    for banned in [
        "std::fs::",
        "std::net::",
        "std::process::",
        "std::thread::",
        "SystemTime",
        "Instant::",
        "sleep",
        "reqwest",
        "tokio",
        "http::",
        "axum",
        "rand::",
    ] {
        assert!(!source.contains(banned), "banned io/clock token: {banned}");
    }
    assert!(
        source.contains("LogicalInstant"),
        "explicit logical time only"
    );
}

#[test]
fn no_real_credentials_or_production_services() {
    let source = strip_comments(&read_source());
    for banned in [
        "OAuth",
        "Bearer ",
        "PRODUCTION_READY",
        "PolicyEngine::production",
        "issue_real",
        "raw_secret",
        "aws_",
        "secret_key",
    ] {
        assert!(
            !source.contains(banned),
            "banned production token: {banned}"
        );
    }
    assert!(source.contains("FakeCredentialBroker"));
    assert!(source.contains("FakeProvider"));
    assert!(source.contains("FakePolicyEvaluator"));
}

#[test]
fn opaque_token_is_not_a_workflow_value() {
    // The credential token type is constructible only inside credential.rs
    // (private newtype); Display is redacted.
    let credential = strip_comments(&module("credential.rs"));
    assert!(credential.contains("struct OpaqueToken"));
    assert!(credential.contains("fn internal("));
    assert!(credential.contains("as_redacted"));
    // No path exposes the inner String.
    assert!(!credential.contains("pub fn inner"));
    assert!(!credential.contains("pub token: String"));
}

#[test]
fn no_wire_serde_in_runtime_security_types() {
    // The runtime security types must not carry Serialize/Deserialize
    // (the frozen static crates do; this layer stays internal).
    for name in [
        "grant.rs",
        "intent.rs",
        "credential.rs",
        "receipt.rs",
        "dispatch.rs",
        "budget.rs",
        "lineage.rs",
        "policy.rs",
        "authority.rs",
        "resource.rs",
    ] {
        let code = strip_comments(&module(name));
        assert!(
            !code.contains("derive(Serialize") && !code.contains("derive(Deserialize"),
            "{name} must not define a wire serialization"
        );
    }
}

#[test]
fn provider_call_only_through_single_dispatch_gate() {
    // The FakeProvider call method is invoked from exactly one place:
    // dispatch.rs. Test code is outside src/.
    for name in [
        "grant.rs",
        "intent.rs",
        "credential.rs",
        "receipt.rs",
        "budget.rs",
        "lineage.rs",
        "policy.rs",
        "authority.rs",
        "resource.rs",
        "infoflow.rs",
        "reconcile.rs",
        "compensation.rs",
    ] {
        let code = strip_comments(&module(name));
        assert!(
            !code.contains(".call("),
            "{name} must not invoke the provider directly"
        );
    }
    let dispatch = strip_comments(&module("dispatch.rs"));
    assert!(
        dispatch.contains("provider.call("),
        "dispatch gate invokes provider"
    );
}

#[test]
fn no_journal_write_path_in_security_crate() {
    // Security authority is a distinct plane: this crate never writes the
    // canonical journal, grants are not stored in semantic state.
    let source = strip_comments(&read_source());
    for banned in [
        "admit_candidate",
        "commit_turn",
        "append_external",
        "JournalWriterFence",
        "publishable",
    ] {
        assert!(
            !source.contains(banned),
            "journal/publish path token: {banned}"
        );
    }
}

#[test]
fn no_af_compiler_dependency() {
    let manifest = manifest();
    assert!(
        !manifest.contains("af-compiler"),
        "P3 publish path untouched"
    );
}

#[test]
fn frozen_static_layer_is_consumed_not_duplicated() {
    // The crate reuses frozen enums/contracts rather than inventing a second
    // signature/policy/taint system.
    let source = strip_comments(&read_source());
    for required in [
        "EffectAtom",
        "af_flow::",
        "UsageMeterRef",
        "EffectReceiptState",
        "FlowKind",
    ] {
        assert!(
            source.contains(required),
            "expected frozen reuse: {required}"
        );
    }
    for banned in [
        "\"RunTask\"",
        "\"CallModel\"",
        "struct SecondEffectSignature",
        "struct TrustScore",
        "allow_all",
    ] {
        assert!(!source.contains(banned), "escape token: {banned}");
    }
}
