//! Static surface constraints (P3/P4 crate convention): the durability
//! model is INTERNAL / NON-WIRE — no new digest domain, no serialization,
//! no file/network/time access, no forbidden checkpoint fields, no
//! production-durability claims, P3 publish gate untouched.

use std::path::Path;

fn src_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read_crate_source() -> String {
    let mut out = String::new();
    let entries = std::fs::read_dir(src_dir()).expect("src dir readable");
    for entry in entries.flatten() {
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

/// Strips `//` and `///` comment lines (and `//!` inner-doc lines), so
/// bans target actual code, not documentation that names the banned things
/// precisely because it forbids them (P4 static_surface convention).
fn strip_comments(source: &str) -> String {
    source
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !(trimmed.starts_with("//"))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn manifest() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("manifest readable")
}

/// INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED is declared where the
/// crate contract lives, and the model limits are stated explicitly.
#[test]
fn internal_non_wire_marker_is_declared() {
    let lib = std::fs::read_to_string(src_dir().join("lib.rs")).expect("lib.rs");
    assert!(
        lib.contains("INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED"),
        "the crate status marker must be present"
    );
    assert!(
        lib.contains("does **not** implement a durable storage")
            && lib.contains("persistence is BLOCKED"),
        "the storage-backend BLOCKED statement must be present"
    );
    assert!(
        lib.contains("is NOT verified"),
        "the cross-process recovery non-claim must be present"
    );
    assert!(
        lib.contains("No wire ABI"),
        "the wire-ABI non-claim must be present"
    );
}

/// No new public digest domain: the source never touches `DigestDomain` or
/// HashV1 — internal digests are plain SHA-256, so the frozen 14-domain
/// registry is untouched.
#[test]
fn no_new_digest_domain() {
    let source = strip_comments(&read_crate_source());
    assert!(
        !source.contains("DigestDomain"),
        "the model must not construct or name digest domains"
    );
    assert!(!source.contains("hash_v1"), "no HashV1 calls");
    assert!(!source.contains("plan-core"), "no plan-core domain string");
    assert!(
        !source.contains("lock-graph"),
        "no lock-graph domain string"
    );
    // Internal digests go through the module-local SHA-256 helper.
    assert!(
        source.contains("Sha256"),
        "internal digests use plain SHA-256 (sha2 crate)"
    );
}

/// No serialization surface: no serde anywhere (source or manifest).
#[test]
fn no_serialization_surface() {
    let source = strip_comments(&read_crate_source());
    assert!(!source.contains("serde"), "no serde in the model source");
    assert!(!source.contains("Serialize"), "no Serialize derives");
    assert!(!source.contains("Deserialize"), "no Deserialize derives");
    let manifest_text = manifest();
    // No `serde` derive dependency for the model's own types; `serde_json`
    // as a dev-only fixture parser (P4 convention) is not a serialization
    // surface of the model.
    assert!(
        !manifest_text.lines().any(|line| {
            let t = line.trim_start();
            t.starts_with("serde ")
                || t.starts_with("serde =")
                || t.starts_with("serde-bytes")
                || t.starts_with("serdederive")
        }),
        "the model crate declares no serde (derive) dependency"
    );
}

/// No file system, network, wall-clock or randomness access in the model
/// source (single-process pure transaction model; the only std::fs is in
/// tests, never in src).
#[test]
fn no_io_or_clock_or_randomness() {
    let source = strip_comments(&read_crate_source());
    for banned in [
        "std::fs",
        "std::net",
        "SystemTime",
        "Instant::",
        "rand",
        "File::",
    ] {
        assert!(
            !source.contains(banned),
            "banned io/clock/random symbol: {banned}"
        );
    }
}

/// Checkpoint snapshots carry none of the forbidden objects
/// (v6 §24.7/§24.19): no leases, fences, worker sessions, credentials,
/// queue positions, scheduler capacity or trace projections.
#[test]
fn checkpoint_has_no_forbidden_fields() {
    let checkpoint_src = strip_comments(
        &std::fs::read_to_string(src_dir().join("checkpoint.rs")).expect("checkpoint.rs"),
    );
    for banned in [
        "RunOwnershipLease",
        "JournalWriterFence",
        "AttemptLease",
        "WorkerSession",
        "CredentialLease",
        "queue_position",
        "scheduler_capacity",
        "trace",
        "audit",
        "secret",
        "credential",
        "lease",
        "fence",
        "heartbeat",
    ] {
        assert!(
            !checkpoint_src
                .to_lowercase()
                .contains(&banned.to_lowercase()),
            "checkpoint.rs must not declare or mention forbidden field: {banned}"
        );
    }
}

/// The model never claims production durability: no production-ready
/// wording, no golden/freeze writes, and the P3 publish gate is not
/// bypassed (no af-compiler dependency; no publishable() call).
#[test]
fn no_production_claims_and_publish_gate_untouched() {
    let source = strip_comments(&read_crate_source());
    for banned in ["PRODUCTION_READY", "production-ready", "Production Ready"] {
        assert!(!source.contains(banned), "no production claim: {banned}");
    }
    assert!(
        !source.contains("golden"),
        "the model never writes or freezes goldens"
    );
    assert!(
        !source.contains("publishable"),
        "the P3 gate is not invoked or bypassed"
    );
    let manifest_text = manifest();
    assert!(
        !manifest_text.contains("af-compiler"),
        "no af-compiler dependency (P3 publish path untouched)"
    );
    assert!(
        manifest_text.contains("af-spec"),
        "frozen vocabulary is consumed through af-spec"
    );
}

/// The command vocabulary stays exactly the frozen 11-command closure and
/// the journal family the frozen 22-name closure — no 12th command, no
/// 23rd event invented anywhere in the model.
#[test]
fn closed_vocabularies_only_via_af_spec() {
    let source = strip_comments(&read_crate_source());
    assert!(
        source.contains("RUNTIME_COMMANDS"),
        "command closure consumed from af-spec"
    );
    assert!(
        source.contains("JOURNAL_EVENT_FAMILY"),
        "journal family consumed from af-spec"
    );
    assert!(
        source.contains("DECISION_EVENT_MAP"),
        "decision mapping consumed from af-spec"
    );
    // No hardcoded command/event name lists beyond the reference payload
    // enum (which is P4's closed vocabulary) — spot-check a few names that
    // must NOT appear as string literals invented here.
    for banned_literal in ["\"RunTask\"", "\"CallModel\"", "\"WriteJournal\""] {
        assert!(
            !source.contains(banned_literal),
            "escape-hatch command literal {banned_literal} must never appear"
        );
    }
}
