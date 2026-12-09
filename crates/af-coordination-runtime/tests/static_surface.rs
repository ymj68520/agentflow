//! Static surface constraints: internal non-wire coordination model,
//! no production runtime, no journal writes, no second truth plane and
//! no duplication of P5/P6 ownership/controller objects.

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

#[test]
fn internal_non_wire_marker_declared() {
    let lib = std::fs::read_to_string(src_dir().join("lib.rs")).unwrap();
    for marker in [
        "INTERNAL / NON-WIRE / NOT PRODUCTION PUBLISHED",
        "Not a production distributed runtime",
        "no wall clock",
        "Reuse, never duplication",
        "no new Workflow Truth plane",
    ] {
        assert!(lib.contains(marker), "missing marker {marker}");
    }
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
        "rand::",
    ] {
        assert!(!source.contains(banned), "banned token: {banned}");
    }
    assert!(source.contains("VirtualTick"));
}

#[test]
fn no_wire_serde_on_coordination_types() {
    let source = strip_comments(&read_source());
    assert!(!source.contains("derive(Serialize"));
    assert!(!source.contains("derive(Deserialize"));
}

#[test]
fn no_journal_write_path() {
    // The coordinator reuses P5 ownership CAS but never appends journal
    // facts, creates commands or admits candidates itself.
    let source = strip_comments(&read_source());
    for banned in [
        "admit_candidate",
        "commit_turn",
        "append_external",
        "create_for_turn",
        "offer_candidate",
        "JournalWriterFence {",
    ] {
        assert!(!source.contains(banned), "journal write token: {banned}");
    }
}

#[test]
fn no_duplicate_ownership_or_attempt_controller() {
    // P5/P6 types are consumed, never re-declared.
    let source = strip_comments(&read_source());
    assert!(!source.contains("struct RunOwnershipRecord"));
    assert!(!source.contains("struct AttemptController"));
    assert!(!source.contains("struct JournalWriterFence"));
    assert!(!source.contains("struct SchedulingTicket"));
    // Reuse evidence.
    assert!(source.contains("DurabilityStore"));
    assert!(source.contains("stage_ownership_acquire"));
}

#[test]
fn scheduler_cannot_mutate_semantic_budget_or_grants() {
    // Effect security types may appear only in the read-only invariant
    // module (type-level quota/budget separation), never in scheduling
    // or admission logic.
    for entry in std::fs::read_dir(src_dir()).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let code = strip_comments(&std::fs::read_to_string(&path).unwrap());
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        for banned in ["EffectGrant", "ExactEffectIntent"] {
            assert!(
                !code.contains(banned),
                "security type {banned} leaked into {name}"
            );
        }
        if name != "invariants.rs" {
            assert!(
                !code.contains("SemanticBudget"),
                "SemanticBudget may only appear in the invariant module, found in {name}"
            );
        }
    }
    // The admission `reserve` is worker-slot capacity, not a budget.
    let admission =
        strip_comments(&std::fs::read_to_string(src_dir().join("admission.rs")).unwrap());
    assert!(admission.contains("CapacityReservation"));
    assert!(!admission.contains("UsageEvidence"));
}

#[test]
fn quota_budget_usage_are_distinct_ledgers() {
    let source = strip_comments(&read_source());
    assert!(source.contains("QuotaLedger"));
    assert!(source.contains("AdmissionController"));
    // Quota never pretends to be run-local semantic budget.
    assert!(!source.contains("struct SemanticBudget"));
}

#[test]
fn region_never_enters_semantic_identity() {
    let source = strip_comments(&read_source());
    // Region ids are coordination strings, never used to derive a
    // CommandId or journal event key.
    assert!(!source.contains("CommandId::derive"));
    assert!(source.contains("RegionId"));
}

#[test]
fn frozen_generation_newtypes_reused_not_redeclared() {
    let source = strip_comments(&read_source());
    for required in [
        "RunOwnerGeneration",
        "CommandDispatchGeneration",
        "ExecutionEpoch",
        "AttemptExecutionGeneration",
    ] {
        assert!(
            source.contains(required),
            "expected reuse of P5 generation type {required}"
        );
        assert!(
            !source.contains(&format!("struct {required}")),
            "must not redeclare {required}"
        );
    }
}

#[test]
fn no_af_compiler_dependency() {
    let manifest =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    assert!(
        !manifest.contains("af-compiler"),
        "P3 publish path untouched"
    );
}

#[test]
fn deterministic_no_thread_races() {
    // All state transitions are plain method calls under deterministic
    // virtual ticks; no concurrency primitives exist in the model.
    let source = strip_comments(&read_source());
    for banned in [
        "Mutex",
        "RwLock",
        "Arc<",
        "Atomic",
        "thread::spawn",
        "async fn",
    ] {
        assert!(
            !source.contains(banned),
            "non-deterministic token: {banned}"
        );
    }
}
