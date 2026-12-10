//! AF-WIN-05A1: explicit platform capability admission for durable execution
//! (AF-WIN-B04 closure).
//!
//! AF-WIN-05A refused Windows durable writes because one probe — "can this
//! directory be opened as a file object?" — failed. The refusal was correct and
//! the inference was too narrow: it made the whole durable contract rest on a
//! single observable fact, said nothing about object identity, volume identity,
//! ownership, private-file protection or atomic publication, and would have
//! admitted any platform that merely happened to open directories.
//!
//! This round replaces the inference with a declared contract in
//! `af_audit_runtime::platform_authority` and these tests are its evidence:
//!
//! 1. the contract names every premise a durable commit depends on, and only
//!    `Support::Available` satisfies the contract — a weak-but-present facility
//!    (`Surrogate`) never does, because a durable write authority is an
//!    execution authority;
//! 2. the two authority-acquisition points refuse **because of the contract**,
//!    not because a directory happened to be unopenable: on a path that does
//!    not exist the historical probe returns `Ok`, yet the gate still refuses;
//! 3. no lock object, record or candidate is created when authority is refused,
//!    so nothing downstream can mistake a half-built store for an admitted one;
//! 4. the platform's *other* capabilities do not leak into the decision: the
//!    native file lock stays usable, read-only observation stays usable, and a
//!    complete non-durable deterministic workflow still runs to a real handler
//!    output.
//!
//! Everything runs in this test binary's own private temporary directory.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::GenesisLockGuard;
use af_audit_runtime::durable::{LocalFileTransactionStorePrototype, LocalRecoveryVerdict};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::klv::KernelLocalWriterViolation;
use af_audit_runtime::platform_authority::{self, Capability, Support};

fn case_dir(label: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "af-win05a1-platform-admission-{}-{label}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a private temporary directory");
    base
}

fn entry_count(directory: &Path) -> usize {
    std::fs::read_dir(directory)
        .map(|iter| iter.filter_map(Result::ok).count())
        .unwrap_or(0)
}

/// Every path below `directory`, relative and sorted. `entry_count` alone cannot
/// distinguish "one directory" from "one owner marker plus two protocol
/// directories", and the refusal evidence has to be the stronger statement.
fn root_entries(directory: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let relative = path
                .strip_prefix(directory)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            found.push(relative);
            if path.is_dir() {
                pending.push(path);
            }
        }
    }
    found.sort();
    found
}

fn writer_record() -> WriterLockRecord {
    WriterLockRecord::new(
        "af-win05a1-authority",
        "af-win05a1-supervisor",
        "store-af-win05a1",
        "owner-af-win05a1",
        "af-win05a1-start-token",
        LocalWriterEpoch::from_u64(1),
        std::process::id(),
        "writer",
    )
    .expect("a valid writer lock record")
}

fn support_ids(capabilities: &[Capability]) -> Vec<&'static str> {
    capabilities.iter().map(|capability| capability.id()).collect()
}

/// The declared matrix, as the compiled binary reports it.
///
/// This test exists so the capability table can be captured as evidence from the
/// artefact that actually runs, rather than transcribed by hand from the source:
/// run it with `-- --exact --nocapture` and the `capability=` lines are the
/// matrix the product compiled in.
#[test]
fn capability_contract_reports_the_declared_matrix() {
    let text = af_audit_runtime::platform_authority::describe();
    let mut capabilities = 0_usize;
    for line in text.lines() {
        if line.starts_with("capability=") {
            capabilities += 1;
            assert!(line.contains(" support="), "row without a support level: {line}");
            assert!(line.contains(" satisfies="), "row without a verdict: {line}");
            assert!(line.contains(" evidence="), "row without evidence: {line}");
        }
    }
    assert_eq!(capabilities, Capability::ALL.len());
    let last = text.lines().last().unwrap_or_default();
    assert!(last.contains(&format!("platform={}", platform_authority::PLATFORM_ID)));
    print!("{text}\n");
}

/// The contract must name every durable premise, with evidence, exactly once.
#[test]
fn capability_table_declares_every_durable_premise() {
    let declared: Vec<Capability> = platform_authority::declarations()
        .iter()
        .map(|row| row.capability)
        .collect();
    assert_eq!(declared.len(), Capability::ALL.len());
    for capability in Capability::ALL {
        assert_eq!(
            declared.iter().filter(|row| **row == capability).count(),
            1,
            "{} must be declared exactly once",
            capability.id()
        );
        let evidence = platform_authority::evidence_of(capability)
            .expect("every declaration carries the measurement that justifies it");
        assert!(!evidence.trim().is_empty());
    }
    assert!(!platform_authority::PLATFORM_ID.is_empty());
    assert_eq!(
        platform_authority::describe().lines().count(),
        Capability::ALL.len() + 1
    );
}

/// The declared support levels are the measured ones for this target, and the
/// aggregate answer follows from them.
#[test]
fn declared_support_levels_match_the_measured_platform() {
    let lock = platform_authority::support_of(Capability::NativeFileLock);
    assert_eq!(
        lock,
        Support::Available,
        "the native file lock was measured working on both targets"
    );

    let unsatisfied = platform_authority::unsatisfied_capabilities();
    let unsatisfied_capabilities: Vec<Capability> =
        unsatisfied.iter().map(|(capability, _)| *capability).collect();

    if cfg!(windows) {
        // Every premise that Windows cannot supply through safe std, each one
        // for its own measured reason. This list is the contract: it is not
        // "the directory could not be opened".
        assert_eq!(
            support_ids(&unsatisfied_capabilities),
            vec![
                "file_object_identity",
                "volume_identity",
                "owner_acl",
                "private_file_protection",
                "atomic_file_publication",
                "directory_durability",
                "process_identity",
                "exit_authority",
            ],
            "the Windows refusal must name every unsatisfied premise"
        );
        assert_eq!(
            platform_authority::support_of(Capability::FileObjectIdentity),
            Support::Surrogate,
            "the Windows object identity is a surrogate, which is not authority"
        );
        assert!(!platform_authority::durable_authority_possible());
        assert!(platform_authority::require_durable_execution_admission().is_err());
    } else {
        assert!(
            unsatisfied_capabilities.is_empty(),
            "the licensed platform must satisfy the whole contract, missing {:?}",
            support_ids(&unsatisfied_capabilities)
        );
        assert!(platform_authority::durable_authority_possible());
        platform_authority::require_durable_execution_admission()
            .expect("the licensed platform passes its own contract");
    }
}

/// A weaker-but-present facility must never stand in for the real one.
///
/// This is the exact inference the previous round could not express: on Windows
/// an object identity *is* obtainable (creation time), and the temptation was to
/// treat that as sufficient. The contract says it is not.
#[test]
fn a_surrogate_capability_never_satisfies_the_durable_contract() {
    assert!(Support::Available.satisfies_durable_authority());
    assert!(!Support::Surrogate.satisfies_durable_authority());
    assert!(!Support::Absent.satisfies_durable_authority());
    assert!(!Support::Unverified.satisfies_durable_authority());

    if cfg!(windows) {
        let denied = platform_authority::require_durable_execution_admission()
            .expect_err("Windows must not pass the durable contract");
        let summary = denied.summary();
        for expected in [
            "volume_identity:absent",
            "owner_acl:absent",
            // AF-WIN-NEXT2 / AR-02A: still unsatisfied, but now a *surrogate*
            // rather than absent — a weaker-but-present facility is explicitly not
            // authority either, which is the whole point of the distinction.
            "private_file_protection:surrogate",
            "directory_durability:absent",
            "file_object_identity:surrogate",
        ] {
            assert!(
                summary.contains(expected),
                "the refusal must name {expected}, got {summary}"
            );
        }
        assert_eq!(denied.platform, platform_authority::PLATFORM_ID);
        assert!(denied.to_string().contains("durable_execution_admission_denied"));
    }
}

/// The writer guard must refuse because of the contract, not because a probe
/// happened to fail.
///
/// The discriminating case is a root that does not exist: the historical
/// directory-durability probe treats `NotFound` as transparent (so that the
/// platform's own missing-path diagnostic is preserved), which means it returns
/// `Ok` there. If the probe were still the gate, this call would proceed into
/// `canonicalize` and fail with a path-approval error. It must instead fail with
/// the admission code, which is only reachable through the declared contract.
#[test]
fn writer_admission_is_decided_by_the_contract_not_by_a_probe() {
    let workspace = case_dir("writer-contract");
    let missing_root = workspace.join("does-not-exist");

    let outcome = LocalKernelWriterGuard::acquire(&missing_root, writer_record());
    if cfg!(windows) {
        assert_eq!(
            outcome.expect_err("no durable authority may be issued"),
            KernelLocalWriterViolation::KernelLockAdmissionBlocked,
            "the refusal must come from the capability contract, before path canonicalisation"
        );
        assert!(
            af_audit_runtime::platform::require_directory_durability(&missing_root).is_ok(),
            "the historical probe is transparent for a missing path, so it cannot be the gate"
        );
        assert!(
            !missing_root.exists(),
            "a refused acquisition must not create the root it was given"
        );
    } else {
        // The licensed platform gets past admission and fails later, on the
        // path itself: the gate must not be what stops it.
        let error = outcome.expect_err("a missing store root cannot hold a lock");
        assert_ne!(
            error,
            KernelLocalWriterViolation::KernelLockAdmissionBlocked,
            "the licensed platform must not be blocked by the admission contract"
        );
    }
    let _ = std::fs::remove_dir_all(&workspace);
}

/// An existing store root on an unlicensed platform is refused for the same
/// declared reason, and nothing is created.
#[test]
fn refused_writer_authority_creates_no_durable_object() {
    let directory = case_dir("writer-refusal");

    match LocalKernelWriterGuard::acquire(&directory, writer_record()) {
        Ok(guard) => {
            if cfg!(windows) {
                panic!("the unlicensed platform must never acquire durable write authority");
            }
            assert!(entry_count(&directory) >= 1);
            drop(guard);
        }
        Err(error) => {
            if !cfg!(windows) {
                panic!("the licensed platform must acquire authority, got {error:?}");
            }
            assert_eq!(error, KernelLocalWriterViolation::KernelLockAdmissionBlocked);
            assert_eq!(
                entry_count(&directory),
                0,
                "a refused acquisition must leave no lock object, record or candidate"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&directory);
}

/// Genesis establishes authority for a whole new namespace, so it must refuse
/// before the `O_EXCL` lock object exists.
#[test]
fn genesis_admission_refuses_before_the_lock_object_exists() {
    let directory = case_dir("genesis-refusal");

    match GenesisLockGuard::establish(&directory, writer_record()) {
        Ok(guard) => {
            if cfg!(windows) {
                panic!("the unlicensed platform must never establish namespace authority");
            }
            assert!(entry_count(&directory) >= 1);
            drop(guard);
        }
        Err(error) => {
            if !cfg!(windows) {
                panic!("the licensed platform must establish authority, got {error}");
            }
            let text = format!("{error}");
            assert!(
                text.contains("GNV-003"),
                "the genesis refusal must reuse the family's admission code, got {text}"
            );
            assert_eq!(
                entry_count(&directory),
                0,
                "no lock object may exist for a namespace that never received authority"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&directory);
}

/// Read-only observation must not need durable authority at all.
#[test]
fn read_only_observation_is_not_blocked_by_the_contract() {
    let directory = case_dir("read-only");
    let observed = LocalFileTransactionStorePrototype::open(&directory, "store-af-win05a1")
        .expect("observing an empty store never needs write authority");
    assert!(matches!(
        observed.verdict,
        LocalRecoveryVerdict::NotCommittedWithEvidence | LocalRecoveryVerdict::PreparedOnly
    ));
    assert_eq!(entry_count(&directory), 0, "observation must not create material");
    let _ = std::fs::remove_dir_all(&directory);
}

/// The native file lock is `Available` and must keep working: a durable
/// admission refusal must not be allowed to break an unrelated capability.
#[test]
fn native_file_lock_contract_is_untouched_by_the_contract() {
    let directory = case_dir("file-lock");
    let lock_path = directory.join("exclusion.lock");

    let first = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("create the lock object");
    first.try_lock().expect("the first exclusive lock");

    let second = std::fs::File::options()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&lock_path)
        .expect("open the same lock object");
    match second.try_lock() {
        Err(std::fs::TryLockError::WouldBlock) => {}
        other => panic!("a second exclusive lock must be refused, got {other:?}"),
    }
    drop(second);

    first.unlock().expect("release the exclusive lock");
    let third = std::fs::File::options()
        .read(true)
        .write(true)
        .create(false)
        .truncate(false)
        .open(&lock_path)
        .expect("reopen the lock object");
    third.try_lock().expect("a released lock must be reacquirable");
    drop(third);

    assert_eq!(
        platform_authority::support_of(Capability::NativeFileLock),
        Support::Available
    );
    let _ = std::fs::remove_dir_all(&directory);
}

/// A complete non-durable deterministic workflow must still run to a real
/// handler output: closing an unsupported durable capability must not close the
/// product.
#[test]
fn volatile_deterministic_workflow_still_runs_to_a_handler_output() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/research-tool-writer.workflow.json"
    );
    let source = std::fs::read_to_string(path).expect("the shipped example workflow");
    let document = af_composition::WorkflowDocument::parse(&source).expect("parse the example");
    let world = af_composition::CompileWorld::load().expect("compile world");
    let admission =
        af_composition::inspect_document(&world, &document).expect("inspect the document");

    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "admission-closure".to_owned());
    inputs.insert("brief".to_owned(), "volatile-control".to_owned());

    let report = af_composition::run_document(&world, &document, &inputs)
        .expect("a non-durable workflow must not need durable authority");
    assert_eq!(report.workflow_outcome.as_deref(), Some("succeeded"));
    let writer = report
        .outputs
        .iter()
        .find(|output| output.node_id == "writer")
        .expect("the writer handler produced an output");
    assert_eq!(
        writer.value,
        "summary:notes:volatile-control:admission-closure|\
sources:notes:volatile-control:admission-closure",
        "the volatile control must show a real handler result, not an empty run"
    );
    assert_eq!(
        admission.publish_blockers().len(),
        3,
        "the volatile control keeps the shipped admission verdict"
    );
}

/// The refusal must be reachable through the *product* entry point, not only
/// through the two guard constructors.
///
/// The product separates two boundaries and this test pins both:
///
/// * `prepare_run` is volatile preparation — it validates and seals the
///   document and reserves a run id in memory, and it must keep working, because
///   refusing it would disable ordinary work for no reason;
/// * `start_driver` is the boundary that *creates the durable store*, and it is
///   the smallest real product path that would mint durable execution authority.
///   On an unlicensed platform it must fail with the admission diagnostic and
///   leave the sandbox byte-for-byte empty: no owner marker, no generation
///   directory, no reservation, and therefore no active worker to reap.
#[test]
fn durable_run_creation_is_refused_at_the_store_boundary() {
    let root = case_dir("product-durable-run");
    let world = af_composition::CompileWorld::load().expect("compile world");
    let mut repository = af_composition::RunRepository::new(world);
    repository.enable_durable_store(&root);

    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/examples/workflow-output.workflow.json"
    );
    let source = std::fs::read_to_string(path).expect("the shipped example workflow");
    let document = af_composition::WorkflowDocument::parse(&source).expect("parse the example");
    let mut inputs = BTreeMap::new();
    inputs.insert("topic".to_owned(), "admission-closure".to_owned());

    // Volatile preparation: allowed on every platform.
    let prepared = repository
        .prepare_run(&document, &inputs, Some("af-win05a1-refusal"))
        .expect("preparing a run is in-memory work and must not need durable authority");
    assert_eq!(root_entries(&root).len(), 0, "preparation must not write durable material");

    match repository.start_driver(&prepared.run_id) {
        Ok(_handle) => {
            if cfg!(windows) {
                panic!("creating a durable store must be refused on this platform");
            }
        }
        Err(error) => {
            if !cfg!(windows) {
                panic!("the licensed platform must create the durable store, got {error}");
            }
            let text = format!("{error}");
            assert!(
                text.contains("KLV-006")
                    || text.contains("GNV-003")
                    || text.contains("durable_execution_admission_denied"),
                "the product refusal must be a typed admission refusal, got {text}"
            );
            assert!(
                text.contains("owner_acl") || text.contains("KLV-006"),
                "the refusal must name the unsatisfied capability, got {text}"
            );
            assert_eq!(
                root_entries(&root).len(),
                0,
                "a refused durable store must leave no owner marker, generation directory or reservation"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}
