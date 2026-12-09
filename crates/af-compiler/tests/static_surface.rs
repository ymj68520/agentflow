//! Static-surface pins for `af-compiler` (mirrors the per-crate
//! `static_surface` style of the static-layer crates).
//!
//! These tests keep the new compiler layer inside the same boundaries every
//! other crate is held to: static-only dependencies, no ambient state, no
//! second opcode registry, only the two pre-registered digest domains, and
//! no public serialization surface on the plan identity.

use std::path::PathBuf;

fn read(relative: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(path).unwrap()
}

fn crate_sources() -> String {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = manifest_dir.join("src");
    let mut sources = String::new();
    let mut entries: Vec<_> = std::fs::read_dir(&src)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|extension| extension == "rs") {
            sources.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
    sources
}

fn assert_absent(haystack: &str, needle: &str, what: &str) {
    assert!(
        !haystack.contains(needle),
        "{what} must not appear in this crate ({needle} found)"
    );
}

#[test]
fn the_crate_depends_only_on_the_static_layer() {
    // Only the [dependencies] section is checked; test-only helpers
    // (serde_json for corpus parsing) live in [dev-dependencies].
    let manifest = read("Cargo.toml");
    let dependencies = manifest
        .split("[dev-dependencies]")
        .next()
        .unwrap_or(&manifest);
    for required in [
        "af-core",
        "af-idl",
        "af-semantic",
        "af-ir",
        "af-effect",
        "af-failure",
        "af-resource",
        "af-flow",
        "af-usage",
        "af-recovery",
        "af-execution",
        "af-contract",
        "af-computation",
        "af-spec",
    ] {
        assert!(
            dependencies.contains(&format!("path = \"../{required}\"")),
            "the required static-layer dependency {required} is missing"
        );
    }
    for forbidden in [
        "tokio",
        "chrono",
        "rand",
        "reqwest",
        "hyper",
        "ureq",
        "walkdir",
        "sha2",
        "serde_json",
    ] {
        assert_absent(
            dependencies,
            &format!("{forbidden} ="),
            &format!("the non-static dependency {forbidden}"),
        );
    }
}

#[test]
fn the_crate_is_pure() {
    let sources = crate_sources();
    for forbidden in [
        "std::time",
        "std::env",
        "std::fs",
        "std::net",
        "std::process",
        "rand::",
        "include_bytes!",
        "include_str!",
        "serde::",
    ] {
        assert_absent(&sources, forbidden, forbidden);
    }
    // The machine sheets are consumed as an explicit caller input: any
    // embedding would have to go through include_str!/include_bytes!,
    // both forbidden above.
}

#[test]
fn the_plan_identity_uses_only_the_two_reserved_digest_domains() {
    let sources = crate_sources();
    assert!(
        sources.contains("DigestDomain::PlanCore"),
        "PlanCore must be the plan identity domain"
    );
    assert!(
        sources.contains("DigestDomain::LockGraph"),
        "LockGraph must be the dependency-closure domain"
    );
    for forbidden in [
        "DigestDomain::SemanticIr",
        "DigestDomain::TypeSchema",
        "DigestDomain::Value",
        "DigestDomain::Provenance",
        "DigestDomain::Artifact",
        "DigestDomain::RunManifest",
        "DigestDomain::JournalEventPayload",
        "DigestDomain::RuntimeCommandPayload",
        "DigestDomain::SemanticExecutionState",
        "DigestDomain::ComponentContract",
        "DigestDomain::ResourceContract",
        "DigestDomain::Conformance",
        "hash_v1",
        "Sha256",
    ] {
        assert_absent(
            &sources,
            forbidden,
            &format!("a direct hash path ({forbidden})"),
        );
    }
}

#[test]
fn there_is_no_second_opcode_registry() {
    let sources = crate_sources();
    // The frozen opcode set is consumed from the af-spec machine authority.
    assert!(
        sources.contains("FROZEN_OPCODES"),
        "the compiler must consume the af-spec frozen opcode set"
    );
    // No symbolic opcode name table and no case-number table is redeclared.
    for forbidden in ["INVOKE@1", "AWAIT@1", "CALL_SUBFLOW@1", "fn case_no"] {
        assert_absent(&sources, forbidden, "a second opcode registry");
    }
}

#[test]
fn no_runtime_truth_creeps_into_the_compiler() {
    let sources = crate_sources();
    for forbidden in [
        "JournalEvent",
        "RuntimeCommand",
        "SemanticExecutionState",
        "TaskAttempt",
        "StartedBarrier",
        "WorkerId",
        "AttemptLease",
        "DispatchFence",
        "Credential",
        "RunManifest",
    ] {
        assert_absent(&sources, forbidden, "a runtime-truth object");
    }
}

#[test]
fn the_plan_core_has_no_public_serialization_surface() {
    let sources = crate_sources();
    for forbidden in ["Serialize", "Deserialize", "serde_json"] {
        assert_absent(&sources, forbidden, "a public plan serialization path");
    }
    // The only publish gate is the explicit machine-defined blocker list.
    assert!(
        sources.contains("fn publishable"),
        "the explicit publish gate must exist"
    );
}
