//! Embedded gate-34 oracle. Each verdict executes a real sandbox continuity
//! operation (RUNTIME), an independent `p42-handoff-child` process
//! (RUNTIME_PROCESS), a source/registry assertion (STRUCTURAL) or an evidence
//! artifact check (EVIDENCE). No verdict is a hardcoded boolean.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{
    GenesisRequest, classify_partial_resolution, commit_first_ordinary_transaction,
    guard_plan_for_genesis, replay_genesis_lineage, verify_genesis_handoff, verify_genesis_lineage,
};
use af_audit_runtime::durable::{LocalDurableTransactionStore, LocalHistoryMaintenance};
use af_audit_runtime::ghv::GenesisHandoffViolation as GHV;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const BASE: &str = "target/p42-gate-continuity";
const STORE: &str = "p42-gate-store";
const OWNER: &str = "p42-gate-owner";
const SUPERVISOR: &str = "p42-gate-supervisor";
const LOCK_NAME: &str = "writer.lock";
const GEN_DIR: &str = "generations";
const TMP_DIR: &str = "tmp";
const OWNER_MARKER: &str = "p33.owner";
const POINTER: &str = "commit.pointer";

// The independent child binary uses its own fixed owner label.
const CHILD_OWNER: &str = "p42-owner";

static SEQ: AtomicU64 = AtomicU64::new(0);

/// One embedded oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GenesisContinuityVerdict {
    pub case_id: String,
    pub passed: bool,
    pub verification_type: String,
    pub detail: String,
}

impl GenesisContinuityVerdict {
    fn runtime(case_id: &str, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            case_id: case_id.to_string(),
            passed,
            verification_type: "RUNTIME".to_string(),
            detail: detail.into(),
        }
    }
    fn process(case_id: &str, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            case_id: case_id.to_string(),
            verification_type: "RUNTIME_PROCESS".to_string(),
            passed,
            detail: detail.into(),
        }
    }
    fn structural(case_id: &str, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            case_id: case_id.to_string(),
            verification_type: "STRUCTURAL".to_string(),
            passed,
            detail: detail.into(),
        }
    }
    fn evidence(case_id: &str, passed: bool, detail: impl Into<String>) -> Self {
        Self {
            case_id: case_id.to_string(),
            verification_type: "EVIDENCE".to_string(),
            passed,
            detail: detail.into(),
        }
    }
}

fn request(run: &str) -> GenesisRequest {
    GenesisRequest {
        store_namespace: format!("p42-gate-namespace-{run}"),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: run.to_string(),
        initial_epoch: 1,
        canonical_material: format!("{run}|empty-genesis-state"),
    }
}

fn writer_record(run: &str) -> WriterLockRecord {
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

fn business_state(label: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p42-gate", label, "retain-standard").expect("key");
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn admitted_sandbox(run: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), OWNER).expect("owner marker");
    fs::canonicalize(&root).expect("canonical sandbox")
}

fn genesis_sandbox(run: &str) -> PathBuf {
    let root = admitted_sandbox(run);
    let admission = af_audit_runtime::durable::genesis::admit_fresh_genesis(
        &root,
        &request(run),
        writer_record(run),
    )
    .expect("genesis admitted");
    admission.publish(None).expect("genesis published");
    root
}

fn child_sandbox(run: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), CHILD_OWNER).expect("child owner marker");
    fs::canonicalize(&root).expect("canonical child sandbox")
}

fn p42_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P42_HANDOFF_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("current exe");
    exe.parent().expect("profile dir").join("p42-handoff-child")
}

fn run_child(args: &[&str]) -> (bool, String) {
    let output = Command::new(p42_child_exe())
        .args(args)
        .output()
        .expect("p42 handoff child runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    )
}

/// Executes the full embedded oracle suite inside gate-owned sandboxes.
#[must_use]
pub fn run_genesis_continuity_oracle(root: &Path) -> Vec<GenesisContinuityVerdict> {
    let mut verdicts = Vec::new();

    // ---- A: first-commit reachability / legacy bypass ----
    {
        let sandbox = admitted_sandbox("a-legacy-v1");
        let mut store = LocalDurableTransactionStore::admit(
            sandbox.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .expect("legacy admit");
        let guard = LocalKernelWriterGuard::acquire(&sandbox, writer_record("a-legacy-v1"))
            .expect("legacy guard");
        // P43 closure: the legacy guarded commit fails closed with GAV-001.
        let retired = store
            .commit_idempotent_with_kernel_guard(
                &guard,
                &business_state("a-legacy"),
                "tx-legacy",
                None,
                1,
            )
            .is_err_and(|error| {
                error.code()
                    == af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV1CommitEntryRequiresAuthority
                        .code()
            });
        verdicts.push(GenesisContinuityVerdict::runtime(
            "A-01-legacy-v1-first-commit-closed",
            retired && !sandbox.join(POINTER).exists(),
            "legacy guard-only commit retired (GAV-001)",
        ));
        // Historical legacy data can only be planted as TEST_ONLY fixture
        // bytes; even then it cannot obtain a genesis handoff.
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            sandbox.clone(),
            STORE.to_string(),
            OWNER,
            &business_state("a-legacy"),
            "tx-legacy",
        )
        .expect("legacy fixture planted");
        let blocked = verify_genesis_handoff(&sandbox, &request("a-legacy-v1")).is_err();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "A-02-legacy-store-no-handoff",
            blocked,
            GHV::HandoffRequestIdentityMismatch.code(),
        ));
    }

    // ---- C: sealed handoff and identity continuity ----
    {
        let sandbox = genesis_sandbox("c-handoff");
        let genesis_id = verify_genesis_lineage(&sandbox, &request("c-handoff"))
            .unwrap()
            .genesis_identity()
            .to_string();
        let handoff = verify_genesis_handoff(&sandbox, &request("c-handoff")).expect("handoff");
        let sealed = handoff.provenance() == "TEST_ONLY_VERIFIED_GENESIS_HANDOFF"
            && handoff.genesis_identity() == genesis_id;
        verdicts.push(GenesisContinuityVerdict::runtime(
            "C-01-sealed-handoff",
            sealed,
            handoff.provenance(),
        ));
        // Lock identity is continuous across the handoff.
        let lineage = verify_genesis_lineage(&sandbox, &request("c-handoff")).unwrap();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "C-02-lock-identity-continuous",
            handoff.lock_inode() == lineage.lock_inode() && handoff.lock_inode() != 0,
            format!("ino={}", handoff.lock_inode()),
        ));
        // A different request is rejected at the handoff boundary.
        let mut wrong = request("c-handoff");
        wrong.canonical_material = "c-handoff|tampered".to_string();
        let rejected = verify_genesis_handoff(&sandbox, &wrong)
            .is_err_and(|e| e.ghv() == Some(GHV::HandoffRequestIdentityMismatch));
        verdicts.push(GenesisContinuityVerdict::runtime(
            "C-03-wrong-request-rejected",
            rejected,
            GHV::HandoffRequestIdentityMismatch.code(),
        ));
    }

    // ---- D: lineage / ordinary commit identity ----
    {
        let sandbox = genesis_sandbox("d-lineage");
        let before = verify_genesis_lineage(&sandbox, &request("d-lineage")).unwrap();
        let mut handoff = verify_genesis_handoff(&sandbox, &request("d-lineage")).unwrap();
        let receipt = commit_first_ordinary_transaction(
            &mut handoff,
            writer_record("d-lineage"),
            &business_state("d-first"),
            "tx-d-1",
            None,
            1,
        )
        .expect("ordinary commit");
        let after = verify_genesis_lineage(&sandbox, &request("d-lineage")).unwrap();
        let preserved = receipt.business_receipt.generation == 2
            && !receipt.second_genesis_minted
            && after.genesis_identity() == before.genesis_identity()
            && after.store_identity() == before.store_identity()
            && after.lock_inode() == before.lock_inode();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "D-01-identity-preserved",
            preserved,
            format!("head {} -> {}", receipt.head_before, receipt.head_after),
        ));
    }

    // ---- E: retention root and GC-safe replay ----
    {
        let sandbox = genesis_sandbox("e-gc");
        let mut handoff = verify_genesis_handoff(&sandbox, &request("e-gc")).unwrap();
        for index in 1..=3 {
            commit_first_ordinary_transaction(
                &mut handoff,
                writer_record("e-gc"),
                &business_state(&format!("e-{index}")),
                &format!("tx-e-{index}"),
                None,
                1,
            )
            .expect("ordinary commit");
        }
        let guard =
            LocalKernelWriterGuard::acquire(&sandbox, writer_record("e-gc")).expect("guard");
        let mut engine =
            LocalHistoryMaintenance::admit(&sandbox, STORE.to_string(), OWNER.to_string())
                .expect("maintenance");
        let raw_plan = engine.plan(&guard, &BTreeSet::new()).expect("raw plan");
        // P43: the engine itself excludes gen-1 unconditionally; the raw gap
        // exposed in P42 is now closed at the only supported maintenance entry.
        let raw_targets_genesis = raw_plan
            .eligible_paths()
            .iter()
            .any(|path| path == "generations/gen-1.snap");
        let safe_plan = guard_plan_for_genesis(&raw_plan);
        let safe_preserves_genesis = safe_plan
            .eligible_paths()
            .iter()
            .all(|path| path != "generations/gen-1.snap");
        engine
            .execute(&guard, &safe_plan, &BTreeSet::new())
            .expect("guarded execution");
        let gen1_retained = sandbox.join(GEN_DIR).join("gen-1.snap").exists();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "E-01-gen1-retained-after-gc",
            !raw_targets_genesis && safe_preserves_genesis && gen1_retained,
            format!("raw-exposed-gap={raw_targets_genesis}, retained={gen1_retained}"),
        ));
        let replay = replay_genesis_lineage(&sandbox, &request("e-gc")).expect("replay");
        verdicts.push(GenesisContinuityVerdict::runtime(
            "E-02-genesis-replay-after-gc",
            replay.verdict == "GENESIS_REPLAY_CONFIRMED" && replay.receipt.generation() == 1,
            replay.verdict,
        ));
    }

    // ---- F: partial-genesis forward resolution ----
    {
        let sandbox = admitted_sandbox("f-partial");
        fs::write(
            sandbox.join(LOCK_NAME),
            b"child_role=writer\nstore_identity=p42-gate-store\n",
        )
        .expect("orphan lock");
        let resolution = classify_partial_resolution(&sandbox, &request("f-partial")).unwrap();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "F-01-lock-only-not-resumable",
            !resolution.permits_forward_resume && resolution.diagnostic.is_some(),
            resolution.verdict.as_str(),
        ));
        let complete = genesis_sandbox("f-complete");
        let resumed =
            af_audit_runtime::durable::genesis::forward_resume(&complete, &request("f-complete"))
                .expect("safe resume of durable genesis");
        verdicts.push(GenesisContinuityVerdict::runtime(
            "F-02-complete-genesis-resumes-by-replay",
            resumed.verdict == "GENESIS_REPLAY_CONFIRMED",
            resumed.verdict,
        ));
    }

    // ---- G: replay / ACK / receipt domain separation ----
    {
        let sandbox = genesis_sandbox("g-replay");
        let mut handoff = verify_genesis_handoff(&sandbox, &request("g-replay")).unwrap();
        let first = commit_first_ordinary_transaction(
            &mut handoff,
            writer_record("g-replay"),
            &business_state("g-first"),
            "tx-g-1",
            None,
            1,
        )
        .expect("commit");
        let facts_after_commit = handoff.live_store().indexed_transactions();
        // Replay the business transaction: no new generation, no duplicate fact.
        let replay_receipt = commit_first_ordinary_transaction(
            &mut handoff,
            writer_record("g-replay"),
            &business_state("g-first"),
            "tx-g-1",
            None,
            1,
        )
        .expect("idempotent replay");
        let no_duplicate = replay_receipt.business_receipt.outcome.as_str()
            == "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
            && handoff.live_store().indexed_transactions() == facts_after_commit;
        verdicts.push(GenesisContinuityVerdict::runtime(
            "G-01-replay-no-duplicate-fact",
            no_duplicate,
            replay_receipt.business_receipt.outcome.as_str(),
        ));
        // Genesis replay is a pure read that never touches the business index.
        let before = handoff.live_store().indexed_transactions();
        replay_genesis_lineage(&sandbox, &request("g-replay")).unwrap();
        replay_genesis_lineage(&sandbox, &request("g-replay")).unwrap();
        let after = verify_genesis_handoff(&sandbox, &request("g-replay"))
            .unwrap()
            .live_store()
            .indexed_transactions();
        verdicts.push(GenesisContinuityVerdict::runtime(
            "G-02-replay-no-permit-reuse",
            before == after && first.business_receipt.generation == 2,
            format!("index {before} -> {after}"),
        ));
    }

    // ---- S: structural registry / matrix ----
    verdicts.push(GenesisContinuityVerdict::structural(
        "S-01-ghv-registry",
        GHV::ALL.len() == super::EXPECTED_GHV_CODES,
        format!("{} GHV codes", GHV::ALL.len()),
    ));
    let faults = af_audit_runtime::p42_matrix::p42_fault_matrix();
    let threats = af_audit_runtime::p42_matrix::p42_threat_matrix();
    verdicts.push(GenesisContinuityVerdict::structural(
        "S-02-matrix-dims",
        faults.len() == super::EXPECTED_FAULT_ROWS && threats.len() == super::EXPECTED_THREAT_ROWS,
        format!("{} faults x {} threats", faults.len(), threats.len()),
    ));
    let unique_diags: std::collections::BTreeSet<&str> =
        faults.iter().map(|row| row.expected_diagnostic).collect();
    verdicts.push(GenesisContinuityVerdict::structural(
        "S-03-fault-diagnostics-unique",
        unique_diags.len() == faults.len(),
        format!("{} unique diagnostics", unique_diags.len()),
    ));

    // ---- H: independent cross-process verdicts ----
    {
        let sandbox = child_sandbox("h-chain");
        let path = sandbox.to_str().unwrap();
        let (ok, genesis_line) = run_child(&["genesis", path, "h-chain"]);
        let (_, commit1) = run_child(&["commit", path, "h-chain", "tx-h-1", "first"]);
        let (_, commit2) = run_child(&["commit", path, "h-chain", "tx-h-2", "second"]);
        let (_, gc) = run_child(&["gc", path, "h-chain"]);
        let (_, replay) = run_child(&["replay-genesis", path, "h-chain"]);
        let genesis_id = genesis_line
            .split_whitespace()
            .find_map(|t| t.strip_prefix("genesis="))
            .unwrap_or("");
        let continuous = ok
            && commit1.contains("gen=2")
            && commit2.contains("gen=3")
            && gc.contains("gen1_retained=true")
            && replay.contains("gen=1")
            && replay.contains(&format!("genesis={genesis_id}"));
        verdicts.push(GenesisContinuityVerdict::process(
            "H-01-four-process-one-genesis",
            continuous,
            format!("gc={gc}; replay={replay}"),
        ));
        let (ok_negative, negative) =
            run_child(&["wrong-handoff", path, "h-chain", "hostile-material"]);
        verdicts.push(GenesisContinuityVerdict::process(
            "H-02-cross-process-wrong-request-rejected",
            ok_negative && negative.contains("GHV-015"),
            negative,
        ));
    }

    // ---- I: evidence artifacts ----
    let corpus = root.join(
        "docs/implementation/drafts/runtime-genesis-authority-continuity/genesis-authority-continuity-oracle.json",
    );
    verdicts.push(GenesisContinuityVerdict::evidence(
        "I-01-python-oracle-corpus",
        corpus.is_file(),
        corpus.display().to_string(),
    ));
    let probe_report = root.join("tools/release-probe/release-independent-probe-228.json");
    verdicts.push(GenesisContinuityVerdict::evidence(
        "I-02-release-probe-report",
        probe_report.is_file(),
        probe_report.display().to_string(),
    ));
    let p41_corpus = root.join(
        "docs/implementation/drafts/runtime-store-genesis-admission/store-genesis-admission-oracle.json",
    );
    verdicts.push(GenesisContinuityVerdict::evidence(
        "I-03-p41-corpus-preserved",
        p41_corpus.is_file(),
        p41_corpus.display().to_string(),
    ));

    verdicts
}
