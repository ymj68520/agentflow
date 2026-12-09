//! Embedded oracle for the P46 mutation-linearization gate (phase 1/2).
//!
//! RUNTIME verdicts exercise the real unified exclusion domain, no-op
//! outcome semantics and fail-closed identity/provenance paths inside unique
//! gate sandboxes. RUNTIME_PROCESS verdicts drive the independent
//! `p46-mutation-race-child` through deterministic phase-barrier files.
//! STRUCTURAL/EVIDENCE verdicts cover the registry, matrix, per-operation
//! scanner, the P46 ledger and the P45 provenance addendum. No verdict is
//! satisfied by an enum variant or constant alone.

use af_audit_runtime::cmv::CleanupMutationViolation as CMV;
use af_audit_runtime::durable::{
    CleanupExclusionGuard, CleanupOutcomeKind, classify_store_provenance, safe_cleanup_linearized,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const STORE: &str = "p46-gate-store";
const OWNER: &str = "p46-gate-owner";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed gate-38 verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MutationLinearizationVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> MutationLinearizationVerdict {
    MutationLinearizationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "mutation_linearization_v1".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> MutationLinearizationVerdict {
    MutationLinearizationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p46_mutation_race_child".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn structural(case_id: &str, passed: bool, detail: &str) -> MutationLinearizationVerdict {
    MutationLinearizationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> MutationLinearizationVerdict {
    MutationLinearizationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "independent_artifact".to_string(),
        verification_type: "EVIDENCE".to_string(),
    }
}

fn sandbox(root: &Path) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = root
        .join("crates/af-audit-runtime/target/p46-gate-sandbox")
        .join(format!("linearization-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("generations")).expect("gen dir");
    fs::create_dir_all(dir.join("tmp")).expect("tmp dir");
    fs::write(dir.join("p33.owner"), OWNER).expect("owner marker");
    fs::canonicalize(dir).expect("canonical sandbox")
}

fn request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-linearization-namespace",
        "af-spec-linearization",
    )
}

fn genesis_store(root: &Path) -> PathBuf {
    let dir = sandbox(root);
    crate::runtime_p43_support::initialize_genesis(&dir, &request(), "p46-gate-supervisor");
    dir
}

fn race_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P46_RACE_CHILD_EXE") {
        return PathBuf::from(path);
    }
    std::env::current_exe()
        .expect("current exe")
        .parent()
        .expect("profile directory")
        .join("p46-mutation-race-child")
}

fn wait_for_phase(path: &Path) {
    for _ in 0..200 {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("phase barrier never appeared at {}", path.display());
}

/// Executes the full embedded gate-38 oracle.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn run_mutation_linearization_oracle(root: &Path) -> Vec<MutationLinearizationVerdict> {
    let mut verdicts = Vec::new();

    // R-01: a verified V1 store completes cleanup under the held domain and
    // keeps genesis/head protected.
    {
        let dir = genesis_store(root);
        let outcome = safe_cleanup_linearized(&dir, OWNER).expect("linearized cleanup");
        let ok = outcome.kind() == CleanupOutcomeKind::CleanupCompleted
            && outcome.lock_observation().as_str() == "CLEANUP_EXCLUSION_HELD"
            && dir.join("generations/gen-1.snap").is_file();
        verdicts.push(runtime(
            "R-01-v1-cleanup-under-exclusion",
            ok,
            "CLEANUP_COMPLETED while holding the shared writer domain",
        ));
    }

    // R-02: an empty owned sandbox is a NO_CANDIDATES observation with no
    // provenance certification.
    {
        let dir = sandbox(root);
        let outcome = safe_cleanup_linearized(&dir, OWNER).expect("noop");
        let ok = outcome.kind() == CleanupOutcomeKind::NoCandidates
            && outcome.provenance_classification().is_none()
            && !outcome.mutation_performed();
        verdicts.push(runtime(
            "R-02-noop-certifies-nothing",
            ok,
            "NO_CANDIDATES carries no provenance/health claim",
        ));
    }

    // R-03: while a writer guard holds the domain, cleanup defers with CMV-017.
    {
        let dir = genesis_store(root);
        let record = crate::runtime_p43_support::writer_record(
            "p46-gate-r03",
            "p46-gate-supervisor",
            STORE,
            OWNER,
        );
        let guard = af_audit_runtime::kernel_writer::LocalKernelWriterGuard::acquire(&dir, record)
            .expect("writer guard");
        let rejected = safe_cleanup_linearized(&dir, OWNER)
            .is_err_and(|e| e.code() == CMV::CleanupContendedWithActiveWriter.code());
        drop(guard);
        let readmitted = safe_cleanup_linearized(&dir, OWNER).is_ok();
        verdicts.push(runtime(
            "R-03-contention-defers-then-readmits",
            rejected && readmitted,
            "CMV-017 under contention, re-admission after release",
        ));
    }

    // R-04: a shared reader lock blocks the exclusive cleanup domain.
    {
        let dir = genesis_store(root);
        let canonical = fs::canonicalize(&dir).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(false)
            .truncate(false)
            .open(canonical.join("writer.lock"))
            .unwrap();
        // af-spec keeps the workspace MSRV 1.85 while the flock API stabilized
        // in 1.89; the pinned build toolchain is 1.96.1, so this gate-only
        // probe carries the established compatibility substitute. The runtime
        // crate itself declares MSRV 1.89 and contains no such allow.
        #[allow(clippy::incompatible_msrv)]
        lock.try_lock_shared().unwrap();
        let rejected =
            CleanupExclusionGuard::try_acquire(&canonical).is_err_and(|e| e.code() == "CMV-017");
        verdicts.push(runtime(
            "R-04-reader-shared-blocks-cleanup",
            rejected,
            "shared flock forces the cleanup deferral",
        ));
    }

    // R-05: a replaced lock inode fails guard revalidation with CMV-026.
    {
        let dir = genesis_store(root);
        let canonical = fs::canonicalize(&dir).unwrap();
        let guard = CleanupExclusionGuard::try_acquire(&canonical).expect("guard");
        let lock_path = canonical.join("writer.lock");
        let replacement = canonical.join("writer.lock.replaced");
        fs::write(&replacement, b"different lock object").unwrap();
        fs::rename(&replacement, &lock_path).unwrap();
        let drifted = guard
            .revalidate_identity()
            .is_err_and(|e| e.code() == "CMV-026");
        verdicts.push(runtime(
            "R-05-lock-inode-drift-rejected",
            drifted,
            "CMV-026 when the held lock object is replaced",
        ));
    }

    // R-06: a corrupted genesis still fails closed with the P45 CPV contract.
    {
        let dir = genesis_store(root);
        let proof = dir.join("generations/gen-1.snap");
        let bytes = fs::read(&proof).unwrap();
        fs::write(&proof, &bytes[..30.min(bytes.len())]).unwrap();
        let before = fs::read_dir(dir.join("generations")).unwrap().count();
        let rejected = safe_cleanup_linearized(&dir, OWNER).is_err();
        let after = fs::read_dir(dir.join("generations")).unwrap().count();
        verdicts.push(runtime(
            "R-06-corrupted-genesis-fail-closed",
            rejected && before == after,
            "P45 provenance gate holds inside the exclusion domain",
        ));
    }

    // R-07: a foreign owner is rejected before any domain entry.
    {
        let dir = genesis_store(root);
        let rejected =
            safe_cleanup_linearized(&dir, "foreign-owner").is_err_and(|e| e.code() == "DLV-004");
        verdicts.push(runtime(
            "R-07-foreign-owner-rejected",
            rejected,
            "owner marker check precedes the exclusion domain",
        ));
    }

    // R-08: a hardlink alias to the protected genesis is refused.
    {
        let dir = genesis_store(root);
        let proof = dir.join("generations/gen-1.snap");
        let alias = dir.join("generations/gen-7.snap");
        fs::hard_link(&proof, &alias).unwrap();
        let rejected = safe_cleanup_linearized(&dir, OWNER).is_err_and(|e| e.code() == "CPV-032");
        verdicts.push(runtime(
            "R-08-hardlink-alias-rejected",
            rejected && proof.is_file(),
            "CPV-032 under the held exclusion domain",
        ));
    }

    // R-09: an unknown-provenance garbage frame fails closed with CPV-020.
    {
        let dir = sandbox(root);
        fs::write(dir.join("generations/gen-1.snap"), b"garbage frame").unwrap();
        let report = classify_store_provenance(&dir, OWNER).expect("classification runs");
        let rejected = safe_cleanup_linearized(&dir, OWNER).is_err_and(|e| e.code() == "CPV-020");
        verdicts.push(runtime(
            "R-09-unknown-provenance-fail-closed",
            report.classification().as_str() == "CORRUPTED_PROTECTED_STORE" && rejected,
            "CPV-020 instead of an implicit legacy branch",
        ));
    }

    // R-10: the legacy V0 owned-teardown contract still completes.
    {
        let dir = sandbox(root);
        let state = crate::runtime_p43_support::business_state("p46-r10");
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state,
            "tx-p46-r10",
        )
        .expect("legacy V0 fixture");
        let outcome = safe_cleanup_linearized(&dir, OWNER).expect("V0 teardown");
        let removed = !dir.join("generations/gen-1.snap").exists();
        verdicts.push(runtime(
            "R-10-legacy-v0-teardown-preserved",
            outcome.mutation_performed() && removed,
            "P33 owned teardown survives inside the new domain",
        ));
    }

    // RUNTIME_PROCESS: the independent p46 race child.
    let exe = race_child_exe();
    // P-01: the child completes a verified cleanup as its own process.
    {
        let dir = genesis_store(root);
        let output = Command::new(&exe)
            .args(["cleanup-once", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("child cleanup runs");
        let line = String::from_utf8_lossy(&output.stdout);
        let ok = output.status.success()
            && line.contains("status=OK")
            && line.contains("lock=CLEANUP_EXCLUSION_HELD");
        verdicts.push(process(
            "P-01-child-cleanup-completes",
            ok,
            "independent process cleanup under the shared domain",
        ));
    }
    // P-02: a writer-hold child forces the cleanup child to defer.
    {
        let dir = genesis_store(root);
        let barrier = dir.join("barriers/p02");
        fs::create_dir_all(&barrier).unwrap();
        let mut writer = Command::new(&exe)
            .args([
                "writer-hold",
                dir.to_str().unwrap(),
                OWNER,
                barrier.to_str().unwrap(),
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("writer child spawns");
        wait_for_phase(&barrier.join("writer-held"));
        let cleanup = Command::new(&exe)
            .args(["cleanup-once", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("cleanup child runs");
        fs::write(barrier.join("writer-release"), b"release\n").unwrap();
        let writer_status = writer.wait().expect("writer child exits");
        let line = String::from_utf8_lossy(&cleanup.stdout);
        let ok = cleanup.status.success()
            && line.contains("status=REJECTED")
            && line.contains("CMV-017")
            && writer_status.success();
        verdicts.push(process(
            "P-02-child-contention-defers",
            ok,
            "cross-process CMV-017 with a phase-barriered writer",
        ));
    }
    // P-03: an out-of-contract role is a usage failure.
    {
        let dir = sandbox(root);
        let output = Command::new(&exe)
            .args(["shell-exec", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("role rejection runs");
        let line = String::from_utf8_lossy(&output.stdout);
        verdicts.push(process(
            "P-03-child-role-contract",
            output.status.code() == Some(2) && line.contains("code=USAGE"),
            "the race child exposes no generic executor",
        ));
    }

    // STRUCTURAL: registry, matrix and scanner.
    let codes: Vec<&str> = CMV::ALL.iter().map(|cmv| cmv.code()).collect();
    let unique = {
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len()
    };
    verdicts.push(structural(
        "S-01-cmv-registry",
        codes.len() == 56 && unique == 56,
        &format!("CMV codes={} unique={unique}", codes.len()),
    ));
    let faults = af_audit_runtime::p46_matrix::p46_fault_matrix();
    let threats = af_audit_runtime::p46_matrix::p46_threat_matrix();
    verdicts.push(structural(
        "S-02-matrix-56x32",
        faults.len() == 56 && threats.len() == 32,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    let summary = crate::runtime_mutation_linearization_evidence::summarize_mutation_sites(root);
    verdicts.push(structural(
        "S-03-per-operation-scan-clean",
        summary.unclassified_reachable_mutation_sites == 0
            && summary.unclassified_reachable_mutation_entries == 0
            && summary.unexplained_nonmutating_token_sites == 0,
        &format!(
            "real={} probes={} imports={} comments={} literals={} unclassified=0",
            summary.real_mutation_sites,
            summary.lock_probe_sites,
            summary.import_sites,
            summary.comment_sites,
            summary.string_literal_sites
        ),
    ));

    // EVIDENCE: the run-level ledger and the P45 addendum.
    let ledger_ok =
        crate::runtime_mutation_linearization_evidence::validate_p46_ledger(root).is_ok();
    verdicts.push(evidence(
        "E-01-p46-ledger-run-backed",
        ledger_ok,
        "25 real launches in the v2 launches[] table (26 logical assertions in a separate \
         assertions[] table), distinct launch/scenario/input keys and recomputed raw digests",
    ));
    let addendum =
        root.join("docs/implementation/evidence/p46-p45-oracle-execution-provenance-addendum.json");
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(addendum).unwrap_or_default()).unwrap_or_default();
    let addendum_ok = value
        .get("cases")
        .and_then(|v| v.as_array())
        .is_some_and(|cases| {
            cases.len() == 256
                && value["summary"]["process_unverifiable"] == 0
                && value["summary"]["blank_actual_values"] == 0
        });
    verdicts.push(evidence(
        "E-02-p45-addendum-complete",
        addendum_ok,
        "256 P45 cases bound with zero unverifiable/blank evidence",
    ));

    verdicts
}
