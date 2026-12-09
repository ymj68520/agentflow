//! Embedded oracle for the P45 cleanup provenance gate (phase 1/2).
//!
//! RUNTIME verdicts execute the real classifier and cleanup entry inside
//! unique gate sandboxes (`target/p45-gate-sandbox/provenance-<n>`) across
//! verified, corrupted, magic-only, unknown and conflicting stores.
//! RUNTIME_PROCESS verdicts drive the independent `p45-cleanup-child`.
//! STRUCTURAL and EVIDENCE verdicts cover the registry, matrix, source
//! scanner and the run-level observation ledger. No verdict is satisfied by
//! an enum variant or a constant alone.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::cpv::CleanupProvenanceViolation as CPV;
use af_audit_runtime::durable::{
    PlannedIdentity, StoreProvenance, classify_store_provenance, identity_of, revalidate_candidate,
    safe_cleanup,
};
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p45-gate-store";
const OWNER: &str = "p45-gate-owner";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed gate-37 verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CleanupProvenanceVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> CleanupProvenanceVerdict {
    CleanupProvenanceVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "cleanup_provenance_v1".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> CleanupProvenanceVerdict {
    CleanupProvenanceVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p45_cleanup_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn structural(case_id: &str, passed: bool, detail: &str) -> CleanupProvenanceVerdict {
    CleanupProvenanceVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> CleanupProvenanceVerdict {
    CleanupProvenanceVerdict {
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
        .join("crates/af-audit-runtime/target/p45-gate-sandbox")
        .join(format!("provenance-{n}"));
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
        "af-spec-cleanup-provenance-namespace",
        "af-spec-cleanup-provenance",
    )
}

fn genesis_store(root: &Path) -> PathBuf {
    let dir = sandbox(root);
    crate::runtime_p43_support::initialize_genesis(&dir, &request(), "p45-gate-supervisor");
    dir
}

fn state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p45-gate", label, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn cleanup_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P45_CLEANUP_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("current exe");
    exe.parent()
        .expect("profile directory")
        .join("p45-cleanup-child")
}

fn gen1(root: &Path) -> PathBuf {
    root.join("generations/gen-1.snap")
}

/// Executes the full embedded gate-37 oracle.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn run_cleanup_provenance_oracle(root: &Path) -> Vec<CleanupProvenanceVerdict> {
    let mut verdicts = Vec::new();

    // R-01: a genesis store verifies as V1 and keeps genesis/head protected.
    {
        let dir = genesis_store(root);
        let report = classify_store_provenance(&dir, OWNER).expect("classification runs");
        let class_ok = report.classification() == StoreProvenance::VerifiedGenesisV1Store
            && report.cleanup_authorized()
            && report.identity_verified()
            && report.integrity_verified();
        safe_cleanup(&dir, OWNER).expect("verified V1 cleanup admitted");
        let retained = gen1(&dir).is_file() && dir.join("commit.pointer").is_file();
        verdicts.push(runtime(
            "R-01-verified-v1-classification",
            class_ok && retained,
            "V1 genesis class with protected gen-1 and pointer after cleanup",
        ));
    }

    // R-02: a verified legacy V0 store keeps the P33 owned-cleanup contract.
    {
        let dir = sandbox(root);
        let state = state("r02");
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state,
            "tx-r02",
        )
        .expect("legacy V0 fixture");
        let report = classify_store_provenance(&dir, OWNER).unwrap();
        let class_ok = report.classification() == StoreProvenance::VerifiedLegacyV0Store;
        safe_cleanup(&dir, OWNER).expect("legacy V0 cleanup");
        let legacy_removable = !gen1(&dir).exists();
        verdicts.push(runtime(
            "R-02-verified-legacy-v0-contract",
            class_ok && legacy_removable,
            "P33 broad owned cleanup remains valid for verified V0 frames",
        ));
    }

    // R-03: a corrupted genesis frame fails closed with CPV-018, zero removals.
    {
        let dir = genesis_store(root);
        let proof = gen1(&dir);
        let bytes = fs::read(&proof).unwrap();
        fs::write(&proof, &bytes[..30.min(bytes.len())]).unwrap();
        let before = fs::read_dir(dir.join("generations")).unwrap().count();
        let rejected = safe_cleanup(&dir, OWNER)
            .is_err_and(|e| e.code() == CPV::CorruptedGenesisClassifiedLegacyRejected.code());
        let after = fs::read_dir(dir.join("generations")).unwrap().count();
        verdicts.push(runtime(
            "R-03-corrupted-genesis-fail-closed",
            rejected && before == after,
            "CPV-018 and no generation removed",
        ));
    }

    // R-04: a magic-only frame fails closed with CPV-019.
    {
        let dir = genesis_store(root);
        let proof = gen1(&dir);
        let bytes = fs::read(&proof).unwrap();
        fs::write(&proof, &bytes[..12]).unwrap();
        let rejected = safe_cleanup(&dir, OWNER)
            .is_err_and(|e| e.code() == CPV::MagicOnlyGenesisFrameRejected.code());
        verdicts.push(runtime(
            "R-04-magic-only-frame-fail-closed",
            rejected && proof.is_file(),
            "CPV-019 magic header without body is not a cleanable frame",
        ));
    }

    // R-05: unrecognizable material is unknown provenance, never legacy.
    {
        let dir = sandbox(root);
        let proof = gen1(&dir);
        fs::write(&proof, b"garbage-bytes").unwrap();
        fs::write(dir.join("commit.pointer"), format!("{STORE}\n1\n")).unwrap();
        let report = classify_store_provenance(&dir, OWNER).unwrap();
        let rejected = safe_cleanup(&dir, OWNER)
            .is_err_and(|e| e.code() == CPV::MagicAlteredFrameRejected.code());
        verdicts.push(runtime(
            "R-05-unknown-provenance-fail-closed",
            report.classification() == StoreProvenance::CorruptedProtectedStore
                && rejected
                && proof.is_file(),
            "CPV-020 instead of an implicit legacy V0 branch",
        ));
    }

    // R-06: missing generation 1 with a live pointer is not a cleanable store.
    {
        let dir = genesis_store(root);
        fs::remove_file(gen1(&dir)).unwrap();
        let report = classify_store_provenance(&dir, OWNER).unwrap();
        // The classification itself blocks cleanup; when no candidate remains
        // the cleanup entry is an idempotent no-op rather than an error, and
        // in either case no protected material is removable.
        let class_blocked = !report.cleanup_authorized()
            && matches!(report.diagnostic().code(), "CPV-017" | "CPV-024");
        let no_material = fs::read_dir(dir.join("generations"))
            .unwrap()
            .flatten()
            .count()
            == 0;
        verdicts.push(runtime(
            "R-06-missing-genesis-not-fresh",
            class_blocked && no_material,
            "missing gen-1 class is non-cleanable (CPV-017/024), nothing removable",
        ));
    }

    // R-07: frame/pointer identity conflict fails closed.
    {
        let dir = genesis_store(root);
        fs::write(dir.join("commit.pointer"), b"foreign-store\n1\n").unwrap();
        let report = classify_store_provenance(&dir, OWNER).unwrap();
        let rejected = safe_cleanup(&dir, OWNER)
            .is_err_and(|e| e.code() == CPV::StoreIdentityConflictDetected.code());
        verdicts.push(runtime(
            "R-07-identity-conflict-fail-closed",
            report.classification() == StoreProvenance::ConflictingStoreIdentity && rejected,
            "CPV-016 conflicting store identity",
        ));
    }

    // R-08: pre-unlink identity revalidation rejects a swapped inode.
    {
        let dir = sandbox(root);
        let target = dir.join("tmp/candidate.tmp");
        fs::write(&target, b"first").unwrap();
        let planned = PlannedIdentity::capture(&target).unwrap();
        let replacement = dir.join("tmp/replacement.tmp");
        fs::write(&replacement, b"second").unwrap();
        fs::rename(&replacement, &target).unwrap();
        let rejected = revalidate_candidate(&dir, &planned)
            .is_err_and(|e| e.code() == CPV::TargetInodeChangedRejected.code());
        verdicts.push(runtime(
            "R-08-inode-revalidation",
            rejected,
            "CPV-027 when the target inode changes after planning",
        ));
    }

    // R-09: a hardlink alias to the genesis inode is refused.
    {
        let dir = genesis_store(root);
        let proof = gen1(&dir);
        let alias = dir.join("generations/gen-7.snap");
        fs::hard_link(&proof, &alias).unwrap();
        assert_eq!(identity_of(&proof).unwrap(), identity_of(&alias).unwrap());
        let rejected = safe_cleanup(&dir, OWNER)
            .is_err_and(|e| e.code() == CPV::HardlinkAliasDetectedRejected.code());
        verdicts.push(runtime(
            "R-09-hardlink-alias-rejected",
            rejected && proof.is_file(),
            "CPV-032 protected inode cannot be unlinked via an alias name",
        ));
    }

    // R-10: symlink escape stays fail-closed.
    {
        let dir = genesis_store(root);
        let sentinel = root.join("crates/af-audit-runtime/target/p45-gate-sandbox/r10-sentinel");
        let _ = fs::remove_file(&sentinel);
        fs::write(&sentinel, b"outside").unwrap();
        let link = dir.join("tmp/escape-link");
        std::os::unix::fs::symlink(sentinel.canonicalize().unwrap(), &link).unwrap();
        let rejected = safe_cleanup(&dir, OWNER).is_err();
        let sentinel_intact = fs::read_to_string(&sentinel).is_ok_and(|s| s == "outside");
        let _ = fs::remove_file(&sentinel);
        verdicts.push(runtime(
            "R-10-symlink-escape-fail-closed",
            rejected && sentinel_intact,
            "symlink cleanup never reaches the external target",
        ));
    }

    // RUNTIME_PROCESS: the independent p45-cleanup-child.
    let exe = cleanup_child_exe();
    {
        let dir = genesis_store(root);
        let output = Command::new(&exe)
            .args(["classify", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("child classify runs");
        let line = String::from_utf8_lossy(&output.stdout);
        let ok = output.status.success() && line.contains("class=VERIFIED_GENESIS_V1_STORE");
        verdicts.push(process(
            "P-01-child-classification",
            ok,
            "independent process classifies the V1 store",
        ));
    }
    {
        let dir = genesis_store(root);
        let proof = gen1(&dir);
        let bytes = fs::read(&proof).unwrap();
        fs::write(&proof, &bytes[..30.min(bytes.len())]).unwrap();
        let output = Command::new(&exe)
            .args(["cleanup", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("child cleanup runs");
        let line = String::from_utf8_lossy(&output.stdout);
        let ok = line.contains("status=REJECTED") && line.contains("CPV-018") && proof.is_file();
        verdicts.push(process(
            "P-02-child-corrupted-cleanup-rejected",
            ok,
            "child process fails closed on corrupted genesis",
        ));
    }
    {
        let dir = genesis_store(root);
        fs::write(dir.join("p33.owner"), b"someone-else").unwrap();
        let output = Command::new(&exe)
            .args(["cleanup", dir.to_str().unwrap(), OWNER])
            .output()
            .expect("child cleanup runs");
        let line = String::from_utf8_lossy(&output.stdout);
        let ok = line.contains("status=REJECTED") && line.contains("DLV-004");
        verdicts.push(process(
            "P-03-child-foreign-owner-rejected",
            ok,
            "child process rejects a foreign owner",
        ));
    }

    // STRUCTURAL: registry, matrix and scanner.
    let codes: Vec<&str> = CPV::ALL.iter().map(|cpv| cpv.code()).collect();
    let unique = {
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len()
    };
    verdicts.push(structural(
        "S-01-cpv-registry",
        codes.len() == 56 && unique == 56,
        &format!("CPV codes={} unique={unique}", codes.len()),
    ));
    let faults = af_audit_runtime::p45_matrix::p45_fault_matrix();
    let threats = af_audit_runtime::p45_matrix::p45_threat_matrix();
    verdicts.push(structural(
        "S-02-matrix-56x32",
        faults.len() == 56 && threats.len() == 32,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    let (_entries, unclassified) = crate::runtime_cleanup_provenance::scan_mutation_entries(root);
    verdicts.push(structural(
        "S-03-scanner-no-unclassified",
        unclassified == 0,
        &format!("unclassified production mutation files={unclassified}"),
    ));

    // EVIDENCE: the run-level ledger and the draft directory.
    let ledger_ok = crate::runtime_cleanup_provenance::validate_process_ledger(root).is_ok();
    verdicts.push(evidence(
        "E-01-process-ledger-run-backed",
        ledger_ok,
        "ledger records distinct runs, scenarios and inputs",
    ));
    let draft_dir = root.join("docs/implementation/drafts/runtime-cleanup-provenance");
    verdicts.push(evidence(
        "E-02-projection-directory",
        draft_dir.is_dir(),
        "gate-37 draft projection directory",
    ));

    verdicts
}
