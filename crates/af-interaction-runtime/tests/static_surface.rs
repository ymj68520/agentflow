//! Static surface constraints (P5–P7 crate convention): the interaction
//! runtime is INTERNAL / NON-WIRE — fake services only, no serde, no I/O, no
//! wall clock, no new digest domain, services never write the journal, Await
//! never touches a worker, the P3 publish gate is untouched, and frozen
//! vocabularies are only consumed.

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

fn read_module(name: &str) -> String {
    std::fs::read_to_string(src_dir().join(name)).expect("module readable")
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

/// The crate status marker and its non-claims are declared in lib.rs.
#[test]
fn internal_non_wire_marker_is_declared() {
    let lib = std::fs::read_to_string(src_dir().join("lib.rs")).expect("lib.rs");
    for marker in [
        "INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED",
        "No HTTP/webhook ingress",
        "no production timer scheduler",
        "no production",
        "No new workflow truth plane",
        "Await allocates no worker and holds no lease",
        "Virtual time is explicit",
        "No detached child",
    ] {
        assert!(lib.contains(marker), "missing marker: {marker}");
    }
}

/// No new digest domain / no HashV1; internal derivations reuse the P5
/// plain-SHA-256 helper.
#[test]
fn no_new_digest_domain() {
    let source = strip_comments(&read_crate_source());
    for banned in ["DigestDomain", "hash_v1", "plan-core", "lock-graph"] {
        assert!(!source.contains(banned), "banned digest symbol: {banned}");
    }
    assert!(
        source.contains("internal_sha2"),
        "internal digests reuse the P5 plain-SHA-256 helper"
    );
}

/// No serialization surface on the model's own types.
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

/// No wall clock, sleep, threads, file/network/process I/O, or randomness in
/// model source; time is explicit VirtualTime input.
#[test]
fn no_io_or_wall_clock() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "std::fs",
        "std::net",
        "std::process",
        "std::thread",
        "TcpStream",
        "SystemTime",
        "Instant",
        "sleep",
        "rand:",
        "File::",
    ] {
        assert!(!source.contains(banned), "banned io/clock symbol: {banned}");
    }
    assert!(
        source.contains("VirtualTime"),
        "time is explicit virtual input"
    );
}

/// No production artifacts: no HTTP server, production scheduler/run
/// service, no real authorization.
#[test]
fn no_production_services() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "HttpServer",
        "axum",
        "actix",
        "PRODUCTION_READY",
        "tokio",
        "issue_grant",
        "CredentialLease {",
    ] {
        assert!(
            !source.contains(banned),
            "banned production symbol: {banned}"
        );
    }
    assert!(
        read_crate_source().contains("TEST"),
        "fake auth/validation are explicitly TEST-scoped"
    );
}

/// Services are pure candidate producers: signal/timer/child modules never
/// call admission, turn commit, journal append or outbox dispatch (only
/// dispatch.rs does the owner-side transport work).
#[test]
fn service_modules_never_write_the_journal() {
    for module in [
        "signal.rs",
        "timer.rs",
        "child.rs",
        "mailbox.rs",
        "identity.rs",
    ] {
        let code = strip_comments(&read_module(module));
        for banned in [
            "admit_candidate",
            "commit_turn",
            "append_external",
            "append_internal",
            "offer_candidate",
            "dispatch_command",
            "ack_delivery",
            "create_checkpoint",
            "JournalWriterFence",
        ] {
            assert!(
                !code.contains(banned),
                "{module} must not contain the owner write path: {banned}"
            );
        }
    }
}

/// Await is a passive durable suspension: the interaction crate's src never
/// touches the P6 worker/lease/controller/permit surface.
#[test]
fn await_never_touches_worker_surface() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "af_worker_protocol",
        "AttemptController",
        "StartPermit",
        "AttemptExecutionLease",
        "begin_effect_capable_execution",
    ] {
        assert!(
            !source.contains(banned),
            "await must not allocate workers: {banned}"
        );
    }
}

/// Frozen vocabularies are consumed; no escape-hatch commands/events; the P3
/// publish path is untouched and there is no af-compiler dependency.
#[test]
fn frozen_vocabulary_consumed_not_reinvented() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "\"RunTask\"",
        "\"RunAgent\"",
        "\"CallModel\"",
        "\"WriteJournal\"",
        "\"CreateInteraction\"",
        "\"MutateState\"",
    ] {
        assert!(!source.contains(banned), "escape hatch literal: {banned}");
    }
    // Frozen fact names are consumed through P4 payload variants.
    for required in [
        "EventPayload::SignalAccepted",
        "EventPayload::TimerFired",
        "EventPayload::ChildStarted",
        "EventPayload::ChildTerminal",
    ] {
        assert!(
            source.contains(required),
            "missing frozen fact usage: {required}"
        );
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
