//! Static surface constraints (P3–P5 crate convention): the worker
//! protocol is INTERNAL / NON-WIRE — no new digest domain, no serde, no
//! I/O, no real effects or credentials, the worker side never touches the
//! journal, the P3 publish gate is untouched, and frozen vocabularies are
//! only consumed (never reinvented).

use std::path::Path;

fn src_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read_crate_source() -> String {
    let mut out = String::new();
    for entry in std::fs::read_dir(src_dir())
        .expect("src dir readable")
        .flatten()
    {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push_str(
                &std::fs::read_to_string(&path)
                    .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display())),
            );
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

fn manifest() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("manifest readable")
}

/// The crate status marker and its non-claims are declared where the
/// contract lives.
#[test]
fn internal_non_wire_marker_is_declared() {
    let lib = std::fs::read_to_string(src_dir().join("lib.rs")).expect("lib.rs");
    assert!(lib.contains("INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED"));
    assert!(lib.contains("No worker wire ABI"));
    assert!(lib.contains("not a production worker service"));
    assert!(lib.contains("Worker does not own the Run"));
    assert!(lib.contains("No real external effects"));
    assert!(lib.contains("Started Barrier is binding"));
}

/// No new digest domain / no HashV1 in the worker protocol source; the
/// internal digests use plain SHA-256 only.
#[test]
fn no_new_digest_domain() {
    let source = strip_comments(&read_crate_source());
    for banned in ["DigestDomain", "hash_v1", "plan-core", "lock-graph"] {
        assert!(!source.contains(banned), "banned digest symbol: {banned}");
    }
    assert!(
        source.contains("internal_sha2"),
        "internal digests go through the P5 plain-SHA-256 helper (no second hash)"
    );
}

/// No serialization surface (no serde on the model's own types).
#[test]
fn no_serialization_surface() {
    let source = strip_comments(&read_crate_source());
    assert!(!source.contains("serde"));
    assert!(!source.contains("Serialize"));
    assert!(!source.contains("Deserialize"));
    let manifest_text = manifest();
    assert!(!manifest_text.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("serde ") || trimmed.starts_with("serde =")
    }));
}

/// No file system, network, process, wall-clock or randomness access in
/// the model source (FakeEffectAdapter has no external I/O — SPEC P6 §11.2).
#[test]
fn no_io_or_external_access() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "std::fs",
        "std::net",
        "std::process",
        "TcpStream",
        "SystemTime",
        "Instant::",
        "Command::",
        "rand:",
        "File::",
    ] {
        assert!(
            !source.contains(banned),
            "banned io/external symbol: {banned}"
        );
    }
}

/// No real authorization artifacts: no EffectGrant issuance, no
/// CredentialLease, no production worker service claims.
#[test]
fn no_real_authority_or_effects() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "EffectGrant::",
        "issue_grant",
        "CredentialLease {",
        "acquire_credential",
        "PRODUCTION_READY",
        "provider_call",
    ] {
        assert!(
            !source.contains(banned),
            "banned production symbol: {banned}"
        );
    }
    // Test-authority tokens are explicitly marked as such.
    assert!(
        read_crate_source().contains("TEST"),
        "test-authority markers exist in docs"
    );
}

/// The worker side never touches the canonical journal: worker.rs has no
/// store-write path at all (typed separation; candidates are the only
/// worker output).
#[test]
fn worker_side_never_touches_journal() {
    let worker_src = std::fs::read_to_string(src_dir().join("worker.rs")).expect("worker.rs");
    let code = strip_comments(&worker_src);
    for banned in [
        "DurabilityStore",
        "offer_candidate",
        "admit_candidate",
        "commit_turn",
        "append_external",
        "append_internal",
        "JournalWriterFence",
        "dispatch_command",
        "ack_delivery",
    ] {
        assert!(
            !code.contains(banned),
            "worker.rs must not reference journal/store write path: {banned}"
        );
    }
}

/// No second truth: frozen vocabularies are consumed from af-spec /
/// af-reference-interpreter / af-durability; no escape-hatch command or
/// invented event family exists; the P3 publish gate is untouched.
#[test]
fn frozen_vocabularies_consumed_not_reinvented() {
    let source = strip_comments(&read_crate_source());
    assert!(source.contains("RUNTIME_COMMANDS") || source.contains("JOURNAL_EVENT_FAMILY"));
    for banned in [
        "\"RunTask\"",
        "\"CallModel\"",
        "\"WriteJournal\"",
        "\"CreateInteraction\"",
    ] {
        assert!(!source.contains(banned), "escape hatch literal: {banned}");
    }
    let manifest_text = manifest();
    assert!(
        !manifest_text.contains("af-compiler"),
        "no af-compiler dependency (P3 publish path untouched)"
    );
    assert!(
        !source.contains("publishable"),
        "the P3 gate is not invoked or bypassed"
    );
}
