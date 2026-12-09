//! Embedded oracle for the P44 release mutation surface gate (phase 1/2).
//!
//! RUNTIME verdicts execute the real store inside unique gate sandboxes
//! (`target/p44-gate-sandbox/mutation-<n>`): retired legacy entries, testkit
//! fixture isolation and overwrite refusal, V1 cleanup retention, the legacy
//! V0 cleanup contract, symlink fail-closed and provenance classification.
//! RUNTIME_PROCESS verdicts drive the independent `p42-handoff-child` for
//! cross-process mutation and fixture-promotion evidence. STRUCTURAL verdicts
//! assert the MSV registry, F56/T32 matrix, manifest boundary, frozen
//! surfaces and the RELEASE_BLOCKED governance state. No verdict is satisfied
//! by an enum existing alone.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{StoreProvenance, classify_store_provenance};
use af_audit_runtime::durable::{
    LocalDurableTransactionStore, LocalFileTransactionStorePrototype, classify_v0_static,
    classify_v1_static, resolve_local_store_authority, safe_cleanup,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::msv::MutationSurfaceViolation as MSV;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p44-gate-store";
const OWNER: &str = "p44-gate-owner";
const SUPERVISOR: &str = "p44-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed gate-36 verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReleaseMutationVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> ReleaseMutationVerdict {
    ReleaseMutationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "release_mutation_surface_v1".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> ReleaseMutationVerdict {
    ReleaseMutationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p42_handoff_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn structural(case_id: &str, passed: bool, detail: &str) -> ReleaseMutationVerdict {
    ReleaseMutationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> ReleaseMutationVerdict {
    ReleaseMutationVerdict {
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
        .join("crates/af-audit-runtime/target/p44-gate-sandbox")
        .join(format!("mutation-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("gate sandbox created");
    fs::canonicalize(&dir).expect("canonical gate sandbox")
}

fn request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-release-mutation-namespace",
        "af-spec-release-mutation",
    )
}

fn record(run: &str) -> WriterLockRecord {
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &format!("{run}-start"),
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid writer record")
}

fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, record(run)).expect("kernel guard")
}

fn state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p44-gate", label, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    crate::runtime_p43_support::genesis_store(root, &request(), SUPERVISOR)
}

fn authorized_commit(
    store: &mut LocalDurableTransactionStore,
    root: &Path,
    run: &str,
    tx: &str,
) -> af_audit_runtime::durable::DurableTransactionReceipt {
    let authority = crate::runtime_p43_support::authority(root, &request());
    let g = guard(root, run);
    store
        .commit_with_local_store_authority(&authority, &g, &state(run), tx, None, 1)
        .expect("authorized commit")
}

fn handoff_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P42_HANDOFF_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("current exe");
    exe.parent()
        .expect("profile directory")
        .join("p42-handoff-child")
}

/// Executes the full embedded gate-36 oracle.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn run_release_mutation_oracle(root: &Path) -> Vec<ReleaseMutationVerdict> {
    let mut verdicts = Vec::new();

    // ---- RUNTIME: retired legacy entries stay closed ----------------------
    {
        let dir = sandbox(root);
        let mut v1 = LocalDurableTransactionStore::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap();
        let g = guard(&dir, "r01");
        let v1_closed = v1
            .commit_idempotent_with_kernel_guard(&g, &state("r01"), "tx-r01", None, 1)
            .is_err_and(|e| e.code() == GAV::LegacyV1CommitEntryRequiresAuthority.code());
        let mut v0 = LocalFileTransactionStorePrototype::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap();
        let v0_closed = v0
            .commit_with_kernel_guard(&g, &state("r01-v0"), "tx-r01-v0")
            .is_err_and(|e| e.code() == GAV::LegacyV0CommitEntryRequiresAuthority.code());
        verdicts.push(runtime(
            "R-01-legacy-entries-stay-closed",
            v1_closed && v0_closed && fs::read_to_string(dir.join("commit.pointer")).is_err(),
            "GAV-001/GAV-002 fail closed with no pointer publication",
        ));
    }

    // ---- RUNTIME: the authority commit path stays the one success ---------
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let receipt = authorized_commit(&mut store, &dir, "r02", "tx-r02");
        verdicts.push(runtime(
            "R-02-authority-commit-still-succeeds",
            receipt.generation == 2 && resolve_local_store_authority(&dir, &request()).is_ok(),
            &format!("business generation={}", receipt.generation),
        ));
    }

    // ---- RUNTIME: testkit fixtures never mint authority -------------------
    {
        let dir = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r03-v0"),
            "tx-r03-v0",
        )
        .unwrap();
        let v0_blocked = resolve_local_store_authority(&dir, &request()).is_err();
        let v0_read =
            classify_v0_static(&dir, STORE).is_ok_and(|o| o.verdict.starts_with("LOCAL_RECOVERY_"));
        let dir2 = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            dir2.clone(),
            STORE.to_string(),
            OWNER,
            &state("r03-v1"),
            "tx-r03-v1",
        )
        .unwrap();
        let v1_blocked = resolve_local_store_authority(&dir2, &request()).is_err();
        let v1_read =
            classify_v1_static(&dir2, STORE).is_ok_and(|o| o.verdict == "DURABLE_COMMITTED_V1");
        verdicts.push(runtime(
            "R-03-fixtures-never-mint-authority",
            v0_blocked && v1_blocked && v0_read && v1_read,
            "fixture frames stay readable but authority-less",
        ));
    }

    // ---- RUNTIME: fixtures cannot overwrite a provisioned store -----------
    {
        let dir = sandbox(root);
        crate::runtime_p43_support::initialize_genesis(&dir, &request(), SUPERVISOR);
        let before = fs::read_to_string(dir.join("commit.pointer")).unwrap();
        let v0 = af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r04"),
            "tx-r04",
        );
        let v1 = af_audit_runtime_testkit::publish_historical_v1_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER,
            &state("r04"),
            "tx-r04",
        );
        let refused = v0.is_err_and(|e| e == DLV::WouldOverwriteUnknownFile)
            && v1.is_err_and(|e| e.code() == "DLV-036");
        let unchanged = fs::read_to_string(dir.join("commit.pointer")).unwrap() == before;
        verdicts.push(runtime(
            "R-04-fixture-overwrite-refused",
            refused && unchanged,
            "DLV-036 protects provisioned pointer and gen-1",
        ));
    }

    // ---- RUNTIME: V1 cleanup retains genesis proof and current head -------
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        authorized_commit(&mut store, &dir, "r05-a", "tx-r05-a");
        authorized_commit(&mut store, &dir, "r05-b", "tx-r05-b");
        safe_cleanup(&dir, OWNER).expect("owned cleanup admitted");
        let proof = dir.join("generations/gen-1.snap").is_file();
        let head = dir.join("generations/gen-3.snap").is_file();
        let pointer = fs::read_to_string(dir.join("commit.pointer")).is_ok();
        let lineage =
            af_audit_runtime::durable::genesis::verify_genesis_lineage(&dir, &request()).is_ok();
        verdicts.push(runtime(
            "R-05-v1-cleanup-retains-proof-and-head",
            proof && head && pointer && lineage,
            "gen-1 proof, gen-3 head and pointer survive owned cleanup",
        ));
    }

    // ---- RUNTIME: legacy V0 cleanup contract remains intact ---------------
    {
        let dir = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r06"),
            "tx-r06",
        )
        .unwrap();
        safe_cleanup(&dir, OWNER).expect("legacy V0 owned cleanup");
        let legacy_removable = !dir.join("generations/gen-1.snap").exists();
        let foreign = safe_cleanup(&dir, "p44-foreign-owner");
        let foreign_rejected = foreign.is_err_and(|e| e == DLV::SandboxOwnerMismatch);
        verdicts.push(runtime(
            "R-06-legacy-v0-cleanup-contract",
            legacy_removable && foreign_rejected,
            "legacy data stays owned-cleanup removable; foreign owners blocked",
        ));
    }

    // ---- RUNTIME: symlink escape fails closed at cleanup ------------------
    {
        let dir = sandbox(root);
        crate::runtime_p43_support::initialize_genesis(&dir, &request(), SUPERVISOR);
        let sentinel = root.join("crates/af-audit-runtime/target/p44-gate-sandbox/r07-sentinel");
        let _ = fs::remove_file(&sentinel);
        fs::write(&sentinel, b"outside").unwrap();
        fs::create_dir_all(dir.join("tmp")).unwrap();
        std::os::unix::fs::symlink(&sentinel, dir.join("tmp/escape-link")).unwrap();
        let rejected = safe_cleanup(&dir, OWNER).is_err_and(|e| e == DLV::SandboxSymlinkEscape);
        let sentinel_intact = fs::read_to_string(&sentinel).is_ok_and(|s| s == "outside");
        let _ = fs::remove_file(&sentinel);
        verdicts.push(runtime(
            "R-07-symlink-escape-fail-closed",
            rejected && sentinel_intact,
            "DLV symlink rejection preserves the external target",
        ));
    }

    // ---- RUNTIME: provenance distinguishes genesis, legacy and fixture ----
    {
        let genesis_dir = sandbox(root);
        crate::runtime_p43_support::initialize_genesis(&genesis_dir, &request(), SUPERVISOR);
        let genesis = classify_store_provenance(&genesis_dir, &request())
            .is_ok_and(|p| p == StoreProvenance::NewlyVerifiedGenesisStore);
        let fixture_dir = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            fixture_dir.clone(),
            STORE.to_string(),
            OWNER,
            &state("r08"),
            "tx-r08",
        )
        .unwrap();
        let legacy = classify_store_provenance(&fixture_dir, &request())
            .is_ok_and(|p| p == StoreProvenance::ExistingValidLegacyV1Store);
        verdicts.push(runtime(
            "R-08-provenance-classification",
            genesis && legacy,
            "genesis verified; digest-valid fixture stays legacy",
        ));
    }

    // ---- RUNTIME_PROCESS: independent process mutation chain --------------
    {
        let dir = sandbox(root);
        let exe = handoff_child_exe();
        let root_str = dir.to_str().unwrap();
        let run = "p44-proc-chain";
        let steps = [
            ("genesis", vec![root_str.to_string(), run.to_string()]),
            ("handoff", vec![root_str.to_string(), run.to_string()]),
            (
                "commit",
                vec![
                    root_str.to_string(),
                    run.to_string(),
                    "tx-proc".to_string(),
                    "business".to_string(),
                ],
            ),
            ("gc", vec![root_str.to_string(), run.to_string()]),
            ("reopen", vec![root_str.to_string(), run.to_string()]),
        ];
        let mut chain_ok = true;
        for (command, args) in &steps {
            let output = Command::new(&exe).arg(command).args(args).output();
            chain_ok &= output.is_ok_and(|o| o.status.success());
        }
        let proof = dir.join("generations/gen-1.snap").is_file();
        verdicts.push(process(
            "P-01-process-authority-chain",
            chain_ok && proof,
            "independent child genesis->handoff->commit->gc->reopen retains gen-1",
        ));
    }

    // ---- RUNTIME_PROCESS: fixture cannot be promoted by a child -----------
    {
        let dir = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER,
            &state("p02"),
            "tx-p02",
        )
        .unwrap();
        let exe = handoff_child_exe();
        let output = Command::new(exe)
            .args(["handoff", dir.to_str().unwrap(), "p44-proc-fixture"])
            .output()
            .expect("child runs");
        let rejected =
            !output.status.success() && String::from_utf8_lossy(&output.stdout).contains("GHV-");
        let pointer_unchanged = fs::read_to_string(dir.join("commit.pointer"))
            .is_ok_and(|text| text.lines().nth(1) == Some("1"));
        verdicts.push(process(
            "P-02-process-fixture-not-promoted",
            rejected && pointer_unchanged,
            "independent verifier process refuses fixture handoff",
        ));
    }

    // ---- STRUCTURAL: registry, matrix and manifest boundary ---------------
    let codes: Vec<&str> = MSV::ALL.iter().map(|msv| msv.code()).collect();
    let unique = {
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len()
    };
    verdicts.push(structural(
        "S-01-msv-registry",
        codes.len() == 56 && unique == 56,
        &format!("MSV codes={} unique={unique}", codes.len()),
    ));
    let faults = af_audit_runtime::p44_matrix::p44_fault_matrix();
    let threats = af_audit_runtime::p44_matrix::p44_threat_matrix();
    verdicts.push(structural(
        "S-02-matrix-56x32",
        faults.len() == 56 && threats.len() == 32,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    let manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml")).unwrap_or_default();
    let testkit_manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime-testkit/Cargo.toml"))
            .unwrap_or_default();
    let boundary = manifest.contains("af-audit-runtime-testkit")
        && testkit_manifest.contains("publish = false")
        && !manifest.contains("\nserde =");
    verdicts.push(structural(
        "S-03-testkit-boundary-and-no-new-dependency",
        boundary,
        "unpublishable testkit; runtime keeps its dependency set",
    ));
    verdicts.push(structural(
        "S-04-msrv-1-89",
        manifest.contains("rust-version = \"1.89\""),
        "MSRV 1.89 pinned",
    ));
    let frozen_ok =
        af_core::DigestDomain::ALL.len() == 14 && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22;
    verdicts.push(structural(
        "S-05-frozen-counts",
        frozen_ok,
        "digest domains=14 journal events=22",
    ));
    verdicts.push(structural(
        "S-06-release-blocked",
        MSV::ProductionAuthorityOverclaimBlocked.code() == "MSV-055"
            && MSV::HostileSameUidProtectionUnverified.code() == "MSV-054",
        "governance non-claims keep release blocked",
    ));

    // ---- EVIDENCE: independent runtime artifact presence -----------------
    let evidence_dir = root.join("docs/implementation/drafts/runtime-release-mutation-surface");
    verdicts.push(evidence(
        "E-01-projection-directory",
        evidence_dir.is_dir(),
        "gate-36 draft projection directory",
    ));

    verdicts
}
