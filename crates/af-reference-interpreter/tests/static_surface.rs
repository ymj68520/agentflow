//! Static-surface pins for the reference interpreter (same discipline as
//! every other crate): no ambient state, no I/O, no second truth source, no
//! wire ABI, and only the frozen closed vocabularies.

use std::path::PathBuf;

fn read(relative: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative)).unwrap()
}

fn crate_sources() -> String {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut entries: Vec<_> = std::fs::read_dir(&src)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    let mut all = String::new();
    for path in entries {
        if path.extension().is_some_and(|extension| extension == "rs") {
            all.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
    all
}

fn assert_absent(haystack: &str, needle: &str, what: &str) {
    assert!(
        !haystack.contains(needle),
        "{what} must not appear ({needle})"
    );
}

#[test]
fn the_reference_interpreter_is_pure_and_single_process() {
    let sources = crate_sources();
    for forbidden in [
        "std::time",
        "std::env",
        "std::fs",
        "std::net",
        "std::process",
        "std::thread",
        "std::sync",
        "rand::",
        "tokio",
        "include_bytes!",
        "include_str!",
        "serde::",
    ] {
        assert_absent(&sources, forbidden, forbidden);
    }
    let manifest = read("Cargo.toml");
    let deps = manifest
        .split("[dev-dependencies]")
        .next()
        .unwrap_or(&manifest);
    for forbidden in ["tokio", "chrono", "rand", "reqwest", "sha2", "serde_json"] {
        assert_absent(deps, &format!("{forbidden} ="), "a runtime dependency");
    }
}

#[test]
fn there_is_no_wire_abi_or_second_hash_path() {
    let sources = crate_sources();
    for forbidden in [
        "Serialize",
        "Deserialize",
        "serde_json",
        "HashV1",
        "hash_v1",
        "Sha256",
        "DigestDomain",
        "ACE1",
    ] {
        assert_absent(&sources, forbidden, "a wire/digest ABI");
    }
}

#[test]
fn the_closed_vocabularies_are_consumed_not_redeclared() {
    let sources = crate_sources();
    // Decisions, commands and the event family come from af-spec.
    assert!(sources.contains("INTERNAL_DECISIONS"));
    assert!(sources.contains("DECISION_EVENT_MAP"));
    assert!(sources.contains("RUNTIME_COMMANDS"));
    assert!(sources.contains("JOURNAL_EVENT_FAMILY"));
    // No literal 12th command and no sixth decision is added.
    for forbidden in [
        "\"RunTask\"",
        "\"CallModel\"",
        "\"WriteJournal\"",
        "\"HandleCaseChosen\"",
        "\"WaitMatched\"",
    ] {
        assert_absent(&sources, forbidden, "an invented command/decision/event");
    }
}

#[test]
fn no_production_runtime_object_is_created() {
    let sources = crate_sources();
    for forbidden in [
        "AttemptLease",
        "RunOwnershipLease",
        "JournalWriterFence",
        "WorkerHeartbeat",
        "QuotaPermit",
        "CredentialLease",
        "DispatchFence",
    ] {
        assert_absent(&sources, forbidden, "a non-semantic physical object");
    }
}

#[test]
fn the_p3_publish_gate_is_not_bypassed() {
    let manifest = read("Cargo.toml");
    // The reference layer must not depend on the compiler crate at all, so
    // it cannot reach the plan type. The gate name appears only in doc
    // comments stating that it stays closed; no code path calls it.
    assert!(!manifest.contains("af-compiler"));
    for line in crate_sources().lines() {
        let code = line.trim_start();
        if code.starts_with("//") {
            continue;
        }
        assert!(
            !code.contains("publishable"),
            "the reference layer must not call the publish gate: {line}"
        );
    }
}
