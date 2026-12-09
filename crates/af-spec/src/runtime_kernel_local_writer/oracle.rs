//! Embedded oracle for the P35 kernel-writer gate (phase 1/2 runtime facts).
//!
//! RUNTIME verdicts execute the real `af-audit-runtime` API inside unique
//! gate sandboxes (`target/p35-gate-sandbox/kernel-gate-<n>`): guarded and
//! guardless commits, released-guard and identity-drift rejection, epoch and
//! revision fencing, real two-description flock contention, recovery, ACK
//! semantics and cleanup ownership. STRUCTURAL verdicts assert the registry,
//! matrix, frozen surfaces and MSRV contract. EVIDENCE verdicts consume
//! independently generated JSON artifacts (probe verifier, semantic
//! inventory, takeover records, 176-case Python oracle) without regenerating
//! them. No verdict is satisfied by an enum existing alone.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dlv::DurableLocalViolation as DLV;
use af_audit_runtime::durable::crash::classification::{
    CommitAckFacts, OrphanEvidence, classify_crash_recovery, reject_missing_ack_as_not_applied,
    reject_pre_sync_durability_claim,
};
use af_audit_runtime::durable::crash::cleanup::crash_safe_cleanup;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    LocalDurableFaultPoint, LocalFileTransactionStorePrototype, LocalRecoveryVerdict,
    classify_v1_static, safe_cleanup,
};
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::klv::KernelLocalWriterViolation as KLV;
use af_audit_runtime::lcr::LocalCrashRecoveryViolation as LCR;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p35-gate-store";
const OWNER: &str = "p35-gate-owner";
const SUPERVISOR: &str = "p35-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct KernelWriterVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

impl KernelWriterVerdict {
    fn structural(case_id: &str, passed: bool, detail: &str) -> Self {
        Self {
            case_id: case_id.to_string(),
            passed,
            detail: detail.to_string(),
            experiment: "structural".to_string(),
            verification_type: "STRUCTURAL".to_string(),
        }
    }

    fn runtime(case_id: &str, passed: bool, detail: &str) -> Self {
        Self {
            case_id: case_id.to_string(),
            passed,
            detail: detail.to_string(),
            experiment: "kernel_writer_guard".to_string(),
            verification_type: "RUNTIME".to_string(),
        }
    }

    fn evidence(case_id: &str, passed: bool, detail: &str) -> Self {
        Self {
            case_id: case_id.to_string(),
            passed,
            detail: detail.to_string(),
            experiment: "independent_artifact".to_string(),
            verification_type: "EVIDENCE".to_string(),
        }
    }
}

fn sandbox(root: &Path) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = root
        .join("crates/af-audit-runtime/target/p35-gate-sandbox")
        .join(format!("kernel-gate-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("gate sandbox created");
    fs::canonicalize(&dir).expect("canonical gate sandbox")
}

fn record(run: &str) -> WriterLockRecord {
    let start = format!("{run}-start");
    WriterLockRecord::new(
        run,
        SUPERVISOR,
        STORE,
        OWNER,
        &start,
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid record")
}

fn state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p35-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn store(root: &Path, fence: u64) -> LocalFileTransactionStorePrototype {
    LocalFileTransactionStorePrototype::admit(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        fence,
    )
    .expect("store admitted")
}

/// P43: deterministic genesis request for this gate's fixtures.
fn p43_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-kernel-writer-namespace",
        "af-spec-kernel-writer",
    )
}

/// P43: a genesis-verified V1 handle through the protected bootstrap.
fn v1_store(root: &Path) -> af_audit_runtime::durable::LocalDurableTransactionStore {
    crate::runtime_p43_support::genesis_store(root, &p43_request(), SUPERVISOR)
}

/// P43: one authorized business commit through the sealed authority.
fn v1_commit(
    handle: &mut af_audit_runtime::durable::LocalDurableTransactionStore,
    root: &Path,
    guard: &LocalKernelWriterGuard,
    state: &ProtectedAppendState,
    tx: &str,
    expected: Option<u64>,
) -> af_audit_runtime::durable::DurableTransactionReceipt {
    let authority = crate::runtime_p43_support::authority(root, &p43_request());
    handle
        .commit_with_local_store_authority(&authority, guard, state, tx, expected, 1)
        .expect("authorized commit")
}

fn pointer_revision(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1)?.parse().ok()
}

/// Executes the full embedded oracle. `root` is the repository root.
#[must_use]
pub fn run_kernel_writer_oracle(root: &Path) -> Vec<KernelWriterVerdict> {
    let mut verdicts = Vec::new();

    // ---- STRUCTURAL: registry, matrices, frozen surfaces, MSRV ----
    let klv_codes: Vec<&str> = KLV::ALL.iter().map(|klv| klv.code()).collect();
    let unique = {
        let mut sorted = klv_codes.clone();
        sorted.sort_unstable();
        sorted.dedup();
        sorted.len()
    };
    let contiguous = klv_codes
        .iter()
        .enumerate()
        .all(|(index, code)| *code == format!("KLV-{:03}", index + 1));
    verdicts.push(KernelWriterVerdict::structural(
        "S-01-klv-registry",
        KLV::ALL.len() == 48 && unique == 48 && contiguous,
        &format!(
            "KLV codes={}, unique={unique}, contiguous={contiguous}",
            KLV::ALL.len()
        ),
    ));

    let faults = af_audit_runtime::p35_matrix::p35_fault_matrix();
    let threats = af_audit_runtime::p35_matrix::p35_threat_matrix();
    verdicts.push(KernelWriterVerdict::structural(
        "S-02-matrix-dimensions",
        faults.len() == 48 && threats.len() == 28,
        &format!("faults={}, threats={}", faults.len(), threats.len()),
    ));
    verdicts.push(KernelWriterVerdict::structural(
        "S-03-governance-codes",
        KLV::KernelLockClaimedAsHostilePrevention.code() == "KLV-045"
            && KLV::KernelLockClaimedAsProductionAuthority.code() == "KLV-046"
            && KLV::KernelLockPowerLossOverclaim.code() == "KLV-047"
            && KLV::KernelReleaseReadinessOpened.code() == "KLV-048"
            && LCR::ChildKillClaimedAsPowerLoss.code() == "LCR-044"
            && LCR::ControlledCrashPromotedToProduction.code() == "LCR-045"
            && LCR::CooperativeLockClaimedHostileProof.code() == "LCR-046",
        "KLV-045..048 and LCR-044..046 stable",
    ));
    verdicts.push(KernelWriterVerdict::structural(
        "S-04-frozen-surfaces",
        af_core::DigestDomain::ALL.len() == 14
            && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
            && crate::opcodes::FROZEN_OPCODES.len() == 13
            && crate::opcodes::INTERNAL_DECISIONS.len() == 5
            && crate::opcodes::RUNTIME_COMMANDS.len() == 11,
        "domains=14 events=22 opcodes=13 decisions=5 commands=11",
    ));
    let manifest =
        fs::read_to_string(root.join("crates/af-audit-runtime/Cargo.toml")).unwrap_or_default();
    verdicts.push(KernelWriterVerdict::structural(
        "S-06-msrv-declaration",
        manifest.contains("rust-version = \"1.89\""),
        "af-audit-runtime rust-version 1.89 declared",
    ));
    let mut allow_hits = 0usize;
    walk_count(
        &root.join("crates/af-audit-runtime/src"),
        "incompatible_msrv",
        &mut allow_hits,
    );
    verdicts.push(KernelWriterVerdict::structural(
        "S-07-no-msrv-allow",
        allow_hits == 0,
        &format!("incompatible_msrv occurrences={allow_hits}"),
    ));
    let deps_ok = manifest.contains("af-core = ")
        && manifest.contains("sha2 = ")
        && manifest.contains("hex = ")
        && !manifest.contains("serde =")
        && !manifest.contains("toml =");
    verdicts.push(KernelWriterVerdict::structural(
        "S-08-dependency-set",
        deps_ok,
        "runtime deps remain af-core/sha2/hex only; no new dependency",
    ));

    // ---- RUNTIME: the guard contract on the real file API ----
    let r01 = sandbox(root);
    let mut s01 = v1_store(&r01);
    let g01 = LocalKernelWriterGuard::acquire(&r01, record("gate-r01")).unwrap();
    let receipt = v1_commit(&mut s01, &r01, &g01, &state("gate-r01"), "tx-r01", None);
    // Genesis occupies gen 1; the first business fact is gen 2.
    verdicts.push(KernelWriterVerdict::runtime(
        "R-01-guarded-commit",
        receipt.generation == 2 && pointer_revision(&r01) == Some(2),
        &format!(
            "generation={}, pointer={:?}",
            receipt.generation,
            pointer_revision(&r01)
        ),
    ));

    let r02 = sandbox(root);
    let mut s02 = v1_store(&r02);
    // P43: the guard-only entry is retired and fails closed with GAV-001
    // even when a valid guard is presented; only the authority entry commits.
    let g02 = LocalKernelWriterGuard::acquire(&r02, record("gate-r02-fail")).unwrap();
    let guardless =
        s02.commit_idempotent_with_kernel_guard(&g02, &state("gate-r02"), "tx-r02", None, 1);
    let no_success = guardless.is_err_and(|error| {
        error.code()
            == af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV1CommitEntryRequiresAuthority
                .code()
    }) && pointer_revision(&r02) == Some(1);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-02-guardless-commit",
        no_success,
        "retired guard-only entry closed; genesis pointer stays at gen 1",
    ));

    let r03 = sandbox(root);
    let mut s03 = v1_store(&r03);
    let mut g03 = LocalKernelWriterGuard::acquire(&r03, record("gate-r03")).unwrap();
    g03.release().unwrap();
    let after_release = s03.commit_with_local_store_authority(
        &crate::runtime_p43_support::authority(&r03, &p43_request()),
        &g03,
        &state("gate-r03"),
        "tx-r03",
        None,
        1,
    );
    let self_check = g03
        .validate_commit(STORE, 1, None, None)
        .is_err_and(|error| error == KLV::LockDescriptorNotHeld);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-03-released-guard",
        after_release.is_err() && self_check,
        "released guard: commit refused, validate_commit=LockDescriptorNotHeld",
    ));

    let r04 = sandbox(root);
    let s04 = store(&r04, 1);
    let foreign = LocalKernelWriterGuard::acquire(
        &r04,
        WriterLockRecord::new(
            "gate-r04",
            SUPERVISOR,
            "p35-foreign-store",
            OWNER,
            "gate-r04-start",
            LocalWriterEpoch::initial(),
            std::process::id(),
            CrashChildRole::Writer.as_str(),
        )
        .unwrap(),
    )
    .unwrap();
    let foreign_err = foreign
        .validate_commit(STORE, 1, None, None)
        .is_err_and(|error| error == KLV::KernelForeignStoreIdentity);
    let _ = s04;
    verdicts.push(KernelWriterVerdict::runtime(
        "R-04-foreign-store",
        foreign_err,
        "foreign store identity rejected with KernelForeignStoreIdentity",
    ));

    let r05 = sandbox(root);
    let g05 = LocalKernelWriterGuard::acquire(&r05, record("gate-r05")).unwrap();
    let stale = g05
        .validate_commit(STORE, 9, None, None)
        .is_err_and(|error| error == KLV::KernelStaleWriterEpoch);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-05-stale-epoch",
        stale,
        "epoch 1 vs fence 9 -> KernelStaleWriterEpoch",
    ));

    let r06 = sandbox(root);
    let g06 = LocalKernelWriterGuard::acquire(&r06, record("gate-r06")).unwrap();
    let drift = g06
        .validate_commit(STORE, 1, Some(2), Some(3))
        .is_err_and(|error| {
            matches!(
                error,
                KLV::KernelPointerRevisionMismatch | KLV::KernelExpectedRevisionMismatch
            )
        });
    verdicts.push(KernelWriterVerdict::runtime(
        "R-06-revision-drift",
        drift,
        "expected revision 2 vs current 3 -> revision mismatch KLV",
    ));

    let r07 = sandbox(root);
    let mut s07 = v1_store(&r07);
    let stale_guard = LocalKernelWriterGuard::acquire(&r07, record("gate-r07")).unwrap();
    fs::remove_file(r07.join("writer.lock")).unwrap();
    let _new_writer = LocalKernelWriterGuard::acquire(&r07, record("gate-r07-coop")).unwrap();
    // The replaced inode is rejected at the authority lock-continuity check.
    let authority = crate::runtime_p43_support::authority(&r07, &p43_request());
    let replaced = s07
        .commit_with_local_store_authority(
            &authority,
            &stale_guard,
            &state("gate-r07"),
            "tx-r07",
            None,
            1,
        )
        .is_err();
    verdicts.push(KernelWriterVerdict::runtime(
        "R-07-lock-replacement",
        replaced && pointer_revision(&r07) == Some(1),
        "replaced lock inode -> authority rejection, no pointer advance",
    ));

    let r08 = sandbox(root);
    let _winner = LocalKernelWriterGuard::acquire(&r08, record("gate-r08-a")).unwrap();
    let second = LocalKernelWriterGuard::acquire(&r08, record("gate-r08-b"));
    let contended = second.is_err_and(|error| error == KLV::KernelLockContended);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-08-two-writer-contention",
        contended,
        "CONFLICTING_SUCCESS=0; second acquire -> KernelLockContended",
    ));

    let r09 = sandbox(root);
    let mut s09 = v1_store(&r09);
    {
        let g = LocalKernelWriterGuard::acquire(&r09, record("gate-r09-a")).unwrap();
        v1_commit(&mut s09, &r09, &g, &state("gate-r09"), "tx-r09", None);
    }
    let outcome = classify_v1_static(r09.clone(), STORE).unwrap();
    // Genesis gen 1 plus one business fact -> committed head at gen 2.
    let recovered = outcome.verdict == "DURABLE_COMMITTED_V1" && outcome.generation == Some(2);
    let no_relock = s09
        .commit_idempotent_with_kernel_guard(
            &LocalKernelWriterGuard::acquire(&r09, record("gate-r09-fail")).unwrap(),
            &state("gate-r09b"),
            "tx-r09-guardless",
            None,
            1,
        )
        .is_err_and(|error| {
            error.code()
                == af_audit_runtime::gav::GlobalAuthorityViolation::LegacyV1CommitEntryRequiresAuthority
                    .code()
        });
    let g2 = LocalKernelWriterGuard::acquire(&r09, record("gate-r09-b")).unwrap();
    let relocked =
        v1_commit(&mut s09, &r09, &g2, &state("gate-r09b"), "tx-r09b", Some(2)).generation == 3;
    verdicts.push(KernelWriterVerdict::runtime(
        "R-09-recovery-relock",
        recovered && no_relock && relocked,
        "recovery needs no lock; writing needs the sealed authority; head advances to gen 3",
    ));

    let r10 = sandbox(root);
    let _held = LocalKernelWriterGuard::acquire(&r10, record("gate-r10")).unwrap();
    let read_only = LocalFileTransactionStorePrototype::open(r10.clone(), STORE).is_ok();
    verdicts.push(KernelWriterVerdict::runtime(
        "R-10-read-only-no-lock",
        read_only && pointer_revision(&r10).is_none(),
        "open() while lock held: read-only, zero mutation",
    ));

    let r11 = sandbox(root);
    let mut s11 = v1_store(&r11);
    let st = state("gate-r11");
    let first = {
        let g1 = LocalKernelWriterGuard::acquire(&r11, record("gate-r11-a")).unwrap();
        v1_commit(&mut s11, &r11, &g1, &st, "tx-same-1", None)
    };
    let second = {
        let g2 = LocalKernelWriterGuard::acquire(&r11, record("gate-r11-b")).unwrap();
        // Distinct identity so the second fact is a new generation rather
        // than an idempotent replay of the first transaction.
        v1_commit(&mut s11, &r11, &g2, &st, "tx-same-2", Some(2))
    };
    // Business facts land at gen 2 and gen 3 on top of the genesis root.
    verdicts.push(KernelWriterVerdict::runtime(
        "R-11-monotonic-resubmit",
        first.generation == 2 && second.generation == 3 && pointer_revision(&r11) == Some(3),
        "distinct business facts: generations 2->3, latest pointer",
    ));

    let r12 = sandbox(root);
    let mut s12 = v1_store(&r12);
    let g12 = LocalKernelWriterGuard::acquire(&r12, record("gate-r12")).unwrap();
    v1_commit(&mut s12, &r12, &g12, &state("gate-r12"), "tx-r12", None);
    // P46: cleanup shares the writer exclusion domain; release the guard so
    // the symlink-escape path (not the new CMV-017 contention path) is tested.
    drop(g12);
    let sentinel = root.join("crates/af-audit-runtime/target/p35-gate-sandbox/r12-sentinel");
    fs::write(&sentinel, b"outside").unwrap();
    std::os::unix::fs::symlink(&sentinel, r12.join("tmp/escape-link")).unwrap();
    let symlink_blocked =
        safe_cleanup(&r12, OWNER).is_err_and(|error| error == DLV::SandboxSymlinkEscape);
    let target_intact = fs::read_to_string(&sentinel).is_ok_and(|text| text == "outside");
    let _ = fs::remove_file(&sentinel);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-12-symlink-escape",
        symlink_blocked && target_intact,
        "symlink cleanup refused, external target byte-intact",
    ));

    let r13 = sandbox(root);
    let s13 = store(&r13, 1);
    let foreign_owner = safe_cleanup(&r13, "p35-gate-foreign-owner")
        .is_err_and(|error| error == DLV::SandboxOwnerMismatch);
    let _ = s13;
    verdicts.push(KernelWriterVerdict::runtime(
        "R-13-foreign-owner-cleanup",
        foreign_owner,
        "owner marker mismatch -> SandboxOwnerMismatch",
    ));

    let r14 = sandbox(root);
    fs::create_dir_all(r14.join("generations")).unwrap();
    fs::create_dir_all(r14.join("tmp")).unwrap();
    fs::write(r14.join("p34.owner"), OWNER.as_bytes()).unwrap();
    fs::write(r14.join("generations/gen-1.snap"), b"snap").unwrap();
    let unknown_preserved = crash_safe_cleanup(&r14, OWNER, &[1], false, true)
        .is_err_and(|error| error == LCR::CleanupUnknownEvidencePreserved);
    let evidence_intact = r14.join("generations/gen-1.snap").is_file();
    verdicts.push(KernelWriterVerdict::runtime(
        "R-14-unknown-recovery-preserved",
        unknown_preserved && evidence_intact,
        "recovery UNKNOWN -> LCR-042, evidence preserved",
    ));

    let r15 = sandbox(root);
    let mut s15 = v1_store(&r15).with_fault(LocalDurableFaultPoint::AckLoss);
    let g15 = LocalKernelWriterGuard::acquire(&r15, record("gate-r15")).unwrap();
    let ack_lost = s15
        .commit_with_local_store_authority(
            &crate::runtime_p43_support::authority(&r15, &p43_request()),
            &g15,
            &state("gate-r15"),
            "tx-r15",
            None,
            1,
        )
        .unwrap();
    let classification = classify_crash_recovery(
        &LocalRecoveryVerdict::Committed,
        CommitAckFacts::synced_ack_unknown(),
        OrphanEvidence::default(),
    )
    .map(|value| value.as_str().to_string());
    let inference_blocked = reject_missing_ack_as_not_applied(false)
        .is_err_and(|error| error == LCR::MissingAckInferredNotApplied);
    verdicts.push(KernelWriterVerdict::runtime(
        "R-15-ack-unknown",
        ack_lost.ack_stage.as_str() == "ACK_LOST_AFTER_LOCAL_COMMIT"
            && classification.as_deref() == Ok("PUBLISHED_ACK_UNKNOWN")
            && inference_blocked,
        "ACK lost stays query-only; NOT_APPLIED inference rejected",
    ));

    let durability_claim_blocked =
        reject_pre_sync_durability_claim(CommitAckFacts::published_sync_incomplete()).is_err();
    verdicts.push(KernelWriterVerdict::runtime(
        "R-16-no-power-loss-inference",
        durability_claim_blocked,
        "pointer present before sync completion cannot claim durability",
    ));

    let provider_blocked = af_audit_runtime::durable_prototype::review_resource_constraints(
        af_audit_runtime::durable_prototype::PrototypeEnvironmentEvidence::default(),
    )
    .into_iter()
    .find(|row| row.item == "provider_unknown_blocked")
    .is_some_and(|row| {
        row.label
            == af_audit_runtime::durable_prototype::PrototypeEvidenceLabel::ProductionEvidenceBlocked
    });
    verdicts.push(KernelWriterVerdict::runtime(
        "R-17-provider-unknown-blocked",
        provider_blocked,
        "provider idempotency contract absent -> ProductionEvidenceBlocked",
    ));

    let r18 = sandbox(root);
    let g18 = LocalKernelWriterGuard::acquire(&r18, record("gate-r18")).unwrap();
    let evidence = g18.evidence();
    let path_inode = fs::metadata(r18.join("writer.lock"))
        .map(|metadata| std::os::unix::fs::MetadataExt::ino(&metadata))
        .unwrap();
    verdicts.push(KernelWriterVerdict::runtime(
        "R-18-lock-evidence-identity",
        evidence.exclusive_confirmed()
            && evidence.lock_inode() == path_inode
            && evidence.lock_inode() != 0,
        &format!(
            "held inode {} equals path inode {path_inode}",
            evidence.lock_inode()
        ),
    ));

    // ---- EVIDENCE: independently generated artifacts ----
    verdicts.push(independent_probe_report(root));
    verdicts.push(semantic_coverage_report(root));
    verdicts.push(takeover_evidence(root));
    verdicts.push(python_oracle_report(root));

    verdicts
}

fn walk_count(dir: &Path, needle: &str, hits: &mut usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_count(&path, needle, hits);
        } else if path.extension().is_some_and(|ext| ext == "rs")
            && let Ok(text) = fs::read_to_string(&path)
        {
            *hits += text.matches(needle).count();
        }
    }
}

fn independent_probe_report(root: &Path) -> KernelWriterVerdict {
    // P45: read the frozen P35-era report (144 probes). The mutable
    // p35-logs/release-probe-independent.json is overwritten by later-phase
    // verifier runs (264 probes at P45); this gate's historical expectation is
    // pinned to the archived 144-era artifact, matching the era-report
    // convention used by the P36/P37/P38 gates.
    let path =
        root.join("docs/implementation/evidence/p36-logs/release-probe-independent-144.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return KernelWriterVerdict::evidence(
            "E-01-independent-probe-report",
            false,
            "independent probe report missing",
        );
    };
    let Ok(report) = serde_json::from_str::<serde_json::Value>(&text) else {
        return KernelWriterVerdict::evidence(
            "E-01-independent-probe-report",
            false,
            "independent probe report unparsable",
        );
    };
    let total = report["total_probes"].as_u64().unwrap_or(0);
    let verified = report["independently_verified"].as_u64().unwrap_or(0);
    let failed = report["failed"].as_u64().unwrap_or(0);
    let env = report["environment_failures"].as_u64().unwrap_or(0);
    let passed =
        total == super::EXPECTED_PROBE_TOTAL && verified == total && failed == 0 && env == 0;
    KernelWriterVerdict::evidence(
        "E-01-independent-probe-report",
        passed,
        &format!(
            "total={total} verified={verified} failed={failed} env={env} (expect {})",
            super::EXPECTED_PROBE_TOTAL
        ),
    )
}

fn semantic_coverage_report(root: &Path) -> KernelWriterVerdict {
    let path =
        root.join("docs/implementation/evidence/p35-logs/release-probe-semantic-coverage.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return KernelWriterVerdict::evidence("E-02-semantic-coverage", false, "report missing");
    };
    let Ok(report) = serde_json::from_str::<serde_json::Value>(&text) else {
        return KernelWriterVerdict::evidence("E-02-semantic-coverage", false, "report unparsable");
    };
    let total = report["summary"]["total_probes"].as_u64().unwrap_or(0);
    let runtime_backed = report["summary"]["runtime_guard_backed_probes"]
        .as_object()
        .map_or(0, serde_json::Map::len);
    let inference_guard = report["summary"]["forbidden_inference"]
        .as_str()
        .is_some_and(|text| text.contains("rejected"));
    let passed = total == super::EXPECTED_PROBE_TOTAL && runtime_backed >= 13 && inference_guard;
    KernelWriterVerdict::evidence(
        "E-02-semantic-coverage",
        passed,
        &format!(
            "mappings={total} runtime_backed={runtime_backed} forbidden_inference_guard={inference_guard}"
        ),
    )
}

fn takeover_evidence(root: &Path) -> KernelWriterVerdict {
    let dir = root.join("docs/implementation/evidence/p35-logs/takeover");
    let Ok(entries) = fs::read_dir(&dir) else {
        return KernelWriterVerdict::evidence(
            "E-03-takeover-records",
            false,
            "takeover dir missing",
        );
    };
    let files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    let mut all_18 = files.len() == 12;
    let mut levels: Vec<String> = Vec::new();
    for path in &files {
        let Ok(text) = fs::read_to_string(path) else {
            all_18 = false;
            continue;
        };
        let Ok(record) = serde_json::from_str::<serde_json::Value>(&text) else {
            all_18 = false;
            continue;
        };
        if record.as_object().map_or(0, serde_json::Map::len) != 18 {
            all_18 = false;
        }
        if let Some(level) = record["evidence_level"].as_str() {
            levels.push(level.to_string());
        }
    }
    let has_termination = levels.iter().any(|level| level == "RUNTIME_TERMINATION");
    KernelWriterVerdict::evidence(
        "E-03-takeover-records",
        all_18 && has_termination,
        &format!(
            "records={} all_18_fields={all_18} termination_evidence={has_termination}",
            files.len()
        ),
    )
}

fn python_oracle_report(root: &Path) -> KernelWriterVerdict {
    let path = root.join("docs/implementation/evidence/p35-logs/kernel-local-writer-oracle.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return KernelWriterVerdict::evidence(
            "E-04-python-oracle-report",
            false,
            "176-case python oracle report missing",
        );
    };
    let Ok(report) = serde_json::from_str::<serde_json::Value>(&text) else {
        return KernelWriterVerdict::evidence(
            "E-04-python-oracle-report",
            false,
            "report unparsable",
        );
    };
    let total = report["summary"]["total_cases"].as_u64().unwrap_or(0);
    let failed = report["summary"]["failed"].as_u64().unwrap_or(0);
    let runtime = report["summary"]["runtime_cases"].as_u64().unwrap_or(0);
    let process = report["summary"]["process_competition_cases"]
        .as_u64()
        .unwrap_or(0);
    let tamper = report["summary"]["tamper_self_check"]
        .as_str()
        .unwrap_or("FAIL");
    let passed = total == super::EXPECTED_ORACLE_CASES
        && failed == 0
        && runtime >= super::MIN_RUNTIME_CASES
        && process >= super::MIN_PROCESS_CASES
        && tamper == "PASS";
    KernelWriterVerdict::evidence(
        "E-04-python-oracle-report",
        passed,
        &format!(
            "total={total} failed={failed} runtime={runtime} process={process} tamper={tamper}"
        ),
    )
}
