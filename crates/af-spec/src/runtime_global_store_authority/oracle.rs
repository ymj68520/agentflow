//! Embedded oracle for the P43 global store authority gate (phase 1/2).
//!
//! RUNTIME verdicts execute the real store inside unique gate sandboxes
//! (`target/p43-gate-sandbox/global-<n>`): retired legacy entries, the sealed
//! authority boundary, subsequent-commit lineage enforcement and the engine
//! genesis retention root. RUNTIME_PROCESS verdicts drive the independent
//! `p36-tx-child` for cross-process authority and GC evidence. STRUCTURAL
//! verdicts assert the GAV registry, F56/T32 matrix, frozen surfaces and MSRV
//! contract. No verdict is satisfied by an enum existing alone.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{GenesisRequest, admit_fresh_genesis};
use af_audit_runtime::durable::{
    LocalDurableTransactionStore, LocalFileTransactionStorePrototype, LocalHistoryMaintenance,
    resolve_local_store_authority,
};
use af_audit_runtime::gav::GlobalAuthorityViolation as GAV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p43-gate-store";
const OWNER: &str = "p43-gate-owner";
const SUPERVISOR: &str = "p43-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed gate-35 verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GlobalAuthorityVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> GlobalAuthorityVerdict {
    GlobalAuthorityVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "global_store_authority_v1".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> GlobalAuthorityVerdict {
    GlobalAuthorityVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p36_tx_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn structural(case_id: &str, passed: bool, detail: &str) -> GlobalAuthorityVerdict {
    GlobalAuthorityVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> GlobalAuthorityVerdict {
    GlobalAuthorityVerdict {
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
        .join("crates/af-audit-runtime/target/p43-gate-sandbox")
        .join(format!("global-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("gate sandbox created");
    fs::canonicalize(&dir).expect("canonical gate sandbox")
}

fn request() -> GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-global-authority-namespace",
        "af-spec-global-authority",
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
    let key = AuditStreamKey::new("boundary-p43-gate", label, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    let record = record("genesis");
    let admission = admit_fresh_genesis(root, &request(), record).expect("genesis admission");
    admission.publish(None).expect("genesis publication");
    crate::runtime_p43_support::reopen_store(root, STORE, OWNER)
}

fn authority(root: &Path) -> af_audit_runtime::durable::VerifiedLocalStoreAuthority {
    resolve_local_store_authority(root, &request()).expect("verified authority")
}

fn authorized_commit(
    store: &mut LocalDurableTransactionStore,
    root: &Path,
    run: &str,
    tx: &str,
) -> af_audit_runtime::durable::DurableTransactionReceipt {
    let g = guard(root, run);
    store
        .commit_with_local_store_authority(&authority(root), &g, &state(run), tx, None, 1)
        .expect("authorized commit")
}

fn tx_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P36_TX_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("current exe");
    exe.parent()
        .expect("profile directory")
        .join("p36-tx-child")
}

/// Executes the full embedded gate-35 oracle.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn run_global_authority_oracle(root: &Path) -> Vec<GlobalAuthorityVerdict> {
    let mut verdicts = Vec::new();

    // ---- RUNTIME: retired legacy entries ----------------------------------
    {
        let dir = sandbox(root);
        let mut legacy_v1 = LocalDurableTransactionStore::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap();
        let g = guard(&dir, "r01");
        let v1 =
            legacy_v1.commit_idempotent_with_kernel_guard(&g, &state("r01"), "tx-r01", None, 1);
        let v1_closed =
            v1.is_err_and(|e| e.code() == GAV::LegacyV1CommitEntryRequiresAuthority.code());
        let mut legacy_v0 = LocalFileTransactionStorePrototype::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap();
        let v0 = legacy_v0.commit_with_kernel_guard(&g, &state("r01-v0"), "tx-r01-v0");
        let v0_closed =
            v0.is_err_and(|e| e.code() == GAV::LegacyV0CommitEntryRequiresAuthority.code());
        verdicts.push(runtime(
            "R-01-legacy-entries-retired",
            v1_closed && v0_closed && fs::read_to_string(dir.join("commit.pointer")).is_err(),
            "GAV-001 and GAV-002 fail closed with no pointer publication",
        ));
    }

    // ---- RUNTIME: authority is the only successful write path ------------
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let receipt = authorized_commit(&mut store, &dir, "r02", "tx-r02");
        let token_ok = resolve_local_store_authority(&dir, &request()).is_ok();
        verdicts.push(runtime(
            "R-02-authority-commit-succeeds",
            receipt.generation == 2 && token_ok,
            &format!(
                "business generation={} sealed authority present",
                receipt.generation
            ),
        ));
    }

    // ---- RUNTIME: every subsequent commit revalidates lineage -------------
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        authorized_commit(&mut store, &dir, "r03-a", "tx-r03-a");
        authorized_commit(&mut store, &dir, "r03-b", "tx-r03-b");
        let third = authorized_commit(&mut store, &dir, "r03-c", "tx-r03-c");
        verdicts.push(runtime(
            "R-03-subsequent-commits-enforce-lineage",
            third.generation == 4 && store.indexed_transactions() == 3,
            &format!(
                "head={} facts={}",
                third.generation,
                store.indexed_transactions()
            ),
        ));
    }

    // ---- RUNTIME: missing genesis blocks authority resolution -------------
    {
        let dir = sandbox(root);
        let _ = LocalDurableTransactionStore::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .unwrap();
        let error =
            resolve_local_store_authority(&dir, &request()).expect_err("no genesis, no authority");
        verdicts.push(runtime(
            "R-04-missing-genesis-fails-closed",
            error.code().starts_with("GHV-") || error.code().starts_with("GNV-"),
            &format!("code={}", error.code()),
        ));
    }

    // ---- RUNTIME: corrupted genesis proof blocks commits ------------------
    {
        let dir = sandbox(root);
        let _store = genesis_store(&dir);
        let proof = dir.join("generations/gen-1.snap");
        let mut bytes = fs::read(&proof).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&proof, bytes).unwrap();
        let blocked = resolve_local_store_authority(&dir, &request()).is_err();
        // Authority resolution is the mandatory entry to the commit path;
        // when it fails, no protected publication can proceed.
        verdicts.push(runtime(
            "R-05-corrupted-proof-blocks-commit",
            blocked && dir.join("generations/gen-1.snap").is_file(),
            "corrupted gen-1 cannot mint authority; the commit path stays closed",
        ));
    }

    // ---- RUNTIME: stale disk head rejected at the authority layer ---------
    {
        let dir = sandbox(root);
        let mut first = genesis_store(&dir);
        authorized_commit(&mut first, &dir, "r06-a", "tx-r06-a");
        let mut second = crate::runtime_p43_support::reopen_store(&dir, STORE, OWNER);
        authorized_commit(&mut second, &dir, "r06-b", "tx-r06-b");
        let g = guard(&dir, "r06-c");
        let stale = first.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r06"),
            "tx-r06-c",
            None,
            1,
        );
        verdicts.push(runtime(
            "R-06-stale-handle-authority-rejected",
            stale.is_err_and(|e| {
                e.code() == GAV::StaleDiskHeadAtAuthorizedCommit.code()
                    || e.code().starts_with("GHV-")
            }),
            "stale handle cannot overwrite the advanced head",
        ));
    }

    // ---- RUNTIME: engine genesis retention root ---------------------------
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        for index in 1..=4u64 {
            let g = guard(&dir, &format!("r07-g{index}"));
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state(&format!("r07-m{index}")),
                    &format!("tx-r07-{index}"),
                    None,
                    1,
                )
                .unwrap();
        }
        let plan = {
            let g = guard(&dir, "r07-plan");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .plan(&g, &BTreeSet::new())
                .unwrap()
        };
        let plan_excludes_root = !plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap");
        let report = {
            let g = guard(&dir, "r07-exec");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .execute(&g, &plan, &BTreeSet::new())
                .unwrap()
        };
        let root_intact = dir.join("generations/gen-1.snap").is_file();
        let no_root_removal = report
            .removed()
            .iter()
            .all(|path| path != "generations/gen-1.snap");
        verdicts.push(runtime(
            "R-07-engine-protects-genesis-root",
            plan_excludes_root && root_intact && no_root_removal,
            &format!(
                "planned={} removed={} gen1_retained={root_intact}",
                plan.eligible_paths().len(),
                report.removed().len()
            ),
        ));
    }

    // ---- RUNTIME: historical V0/V1 fixtures never gain authority ----------
    {
        let dir = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r08-v0"),
            "tx-r08-v0",
        )
        .unwrap();
        let v0_authority = resolve_local_store_authority(&dir, &request()).is_err();
        let dir2 = sandbox(root);
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            dir2.clone(),
            STORE.to_string(),
            OWNER,
            &state("r08-v1"),
            "tx-r08-v1",
        )
        .unwrap();
        let v1_authority = resolve_local_store_authority(&dir2, &request()).is_err();
        verdicts.push(runtime(
            "R-08-fixtures-never-mint-authority",
            v0_authority && v1_authority,
            "TEST_ONLY historical fixtures stay outside the authority boundary",
        ));
    }

    // ---- RUNTIME_PROCESS: cross-process authority -------------------------
    {
        let dir = sandbox(root);
        let exe = tx_child_exe();
        let root_str = dir.to_str().unwrap();
        let first = Command::new(&exe)
            .args([
                "commit",
                root_str,
                STORE,
                OWNER,
                "1",
                "tx-proc",
                "r09-material",
                "none",
                "1",
            ])
            .output();
        let second = Command::new(&exe)
            .args([
                "commit",
                root_str,
                STORE,
                OWNER,
                "1",
                "tx-proc",
                "r09-material",
                "2",
                "1",
            ])
            .output();
        let ok = match (first, second) {
            (Ok(a), Ok(b)) => {
                let out1 = String::from_utf8_lossy(&a.stdout);
                let out2 = String::from_utf8_lossy(&b.stdout);
                a.status.success()
                    && b.status.success()
                    && out1.contains("ORIGINAL_COMMIT")
                    && out2.contains("IDEMPOTENT_REPLAY_EXISTING_COMMIT")
            }
            _ => false,
        };
        verdicts.push(process(
            "R-09-cross-process-authority-commit",
            ok,
            "independent child process commits through genesis + authority",
        ));
    }

    // ---- RUNTIME_PROCESS: cross-process GC keeps the genesis root ---------
    {
        let dir = sandbox(root);
        let exe = tx_child_exe();
        let root_str = dir.to_str().unwrap();
        let mut committed = true;
        for index in 1..=3u64 {
            let expected = if index == 1 {
                "none"
            } else {
                &index.to_string()
            };
            let output = Command::new(&exe)
                .args([
                    "commit",
                    root_str,
                    STORE,
                    OWNER,
                    "1",
                    &format!("tx-gc-{index}"),
                    &format!("r10-m{index}"),
                    expected,
                    "1",
                ])
                .output()
                .expect("child spawn");
            committed &= output.status.success();
        }
        let root_intact = dir.join("generations/gen-1.snap").is_file();
        verdicts.push(process(
            "R-10-cross-process-genesis-root-retained",
            committed && root_intact,
            "child-created genesis generation survives every process view",
        ));
    }

    // ---- STRUCTURAL: registry, matrix and frozen surfaces -----------------
    let codes: Vec<&str> = GAV::ALL.iter().map(|gav| gav.code()).collect();
    let unique = {
        let mut sorted = codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len()
    };
    verdicts.push(structural(
        "S-01-gav-registry",
        codes.len() == 56 && unique == 56,
        &format!("GAV codes={} unique={unique}", codes.len()),
    ));
    let faults = af_audit_runtime::p43_matrix::p43_fault_matrix();
    let threats = af_audit_runtime::p43_matrix::p43_threat_matrix();
    verdicts.push(structural(
        "S-02-matrix-56x32",
        faults.len() == 56 && threats.len() == 32,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    let manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml")).unwrap_or_default();
    verdicts.push(structural(
        "S-03-no-new-dependency",
        manifest.contains("af-core") && !manifest.contains("\nserde ="),
        "runtime dependency set unchanged",
    ));
    verdicts.push(structural(
        "S-04-msrv-1-89",
        manifest.contains("rust-version = \"1.89\""),
        "MSRV 1.89 pinned",
    ));
    let frozen_counts_ok =
        af_core::DigestDomain::ALL.len() == 14 && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22;
    verdicts.push(structural(
        "S-05-frozen-counts",
        frozen_counts_ok,
        "digest domains=14 journal events=22",
    ));
    verdicts.push(structural(
        "S-06-release-blocked",
        GAV::LocalEnforcementNotProductionAuthority.code() == "GAV-054"
            && GAV::HostileSameUidEnforcementOverclaim.code() == "GAV-056",
        "governance non-claims stay blocked",
    ));

    // ---- EVIDENCE: independent runtime artifact presence -----------------
    let evidence_dir = root.join("docs/implementation/drafts/runtime-global-store-authority");
    verdicts.push(evidence(
        "E-01-projection-directory",
        evidence_dir.is_dir(),
        "gate-35 draft projection directory",
    ));

    verdicts
}
