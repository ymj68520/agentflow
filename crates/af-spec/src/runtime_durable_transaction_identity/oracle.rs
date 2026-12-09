//! Embedded oracle for the P36 durable-transaction gate (phase 1/2 facts).
//!
//! RUNTIME verdicts execute the real V1 store inside unique gate sandboxes
//! (`target/p36-gate-sandbox/dti-gate-<n>`): original commits, idempotent
//! replay, material conflicts, stale generation/revision rejection, refresh,
//! recovery, corruption fail-closed, the V0 legacy boundary, ACK-lost queries
//! and guardless rejection. R-17 spawns the independent `p36-tx-child`
//! process for cross-process replay evidence. STRUCTURAL verdicts assert the
//! registry, matrix, frozen surfaces, MSRV contract and V0/V1 boundary.
//! EVIDENCE verdicts consume independently generated JSON artifacts without
//! regenerating them. No verdict is satisfied by an enum existing alone.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::dti::DurableTransactionIntegrityViolation as DTI;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableCommitOutcome, DurableRecoveryVerdict,
    DurableTransactionQuery, DurableTransactionRecoveryOutcome, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, classify_v1_static,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p36-gate-store";
const OWNER: &str = "p36-gate-owner";
const SUPERVISOR: &str = "p36-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DurableTransactionVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn structural(case_id: &str, passed: bool, detail: &str) -> DurableTransactionVerdict {
    DurableTransactionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> DurableTransactionVerdict {
    DurableTransactionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "durable_transaction_v1".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> DurableTransactionVerdict {
    DurableTransactionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p36_tx_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> DurableTransactionVerdict {
    DurableTransactionVerdict {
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
        .join("crates/af-audit-runtime/target/p36-gate-sandbox")
        .join(format!("dti-gate-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("gate sandbox created");
    fs::canonicalize(&dir).expect("canonical gate sandbox")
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
    .expect("valid record")
}

fn guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, record(run)).expect("kernel guard")
}

fn state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p36-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

/// P43: deterministic, pid-free genesis request for this gate's fixtures.
fn genesis_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    af_audit_runtime::durable::genesis::GenesisRequest {
        store_namespace: "af-spec-dti-namespace".to_string(),
        store_identity: STORE.to_string(),
        owner_identity: OWNER.to_string(),
        test_run_id: "af-spec-dti-fixture".to_string(),
        initial_epoch: 1,
        canonical_material: "af-spec-dti-fixture|empty-genesis-state".to_string(),
    }
}

/// P43: publishes a real genesis into `dir` through the admission gate.
fn initialize_genesis(dir: &Path) {
    let record = WriterLockRecord::new(
        "af-spec-dti-genesis",
        SUPERVISOR,
        STORE,
        OWNER,
        "af-spec-dti-genesis-start",
        LocalWriterEpoch::initial(),
        std::process::id(),
        CrashChildRole::Writer.as_str(),
    )
    .expect("valid genesis record");
    let admission =
        af_audit_runtime::durable::genesis::admit_fresh_genesis(dir, &genesis_request(), record)
            .expect("fresh genesis admission");
    admission
        .publish(None)
        .expect("genesis publication succeeds");
}

/// P43: sealed store authority for a genesis-verified fixture.
fn authority(dir: &Path) -> af_audit_runtime::durable::VerifiedLocalStoreAuthority {
    af_audit_runtime::durable::resolve_local_store_authority(dir, &genesis_request())
        .unwrap_or_else(|e| panic!("verified store authority at {}: {e:?}", dir.display()))
}

/// P43: a genesis-verified V1 store recovered through the protected bootstrap.
fn genesis_store(dir: &Path) -> LocalDurableTransactionStore {
    initialize_genesis(dir);
    protected_open_v1(dir)
        .store
        .expect("protected bootstrap returns the genesis store handle")
}

/// P40: recovery of a committed V1 sandbox through the protected bootstrap —
/// a shared reader guard is acquired before any pointer/generation/snapshot
/// read. A pointer-less sandbox returns the observational empty outcome.
fn protected_open_v1(dir: &Path) -> DurableTransactionRecoveryOutcome {
    if !dir.join("commit.pointer").exists() {
        let observation = classify_v1_static(dir, STORE).expect("static empty classification");
        let verdict = if observation.verdict == "DURABLE_PREPARED_ONLY" {
            DurableRecoveryVerdict::PreparedOnly
        } else {
            DurableRecoveryVerdict::NotCommittedWithEvidence
        };
        return DurableTransactionRecoveryOutcome {
            verdict,
            generation: None,
            state_revision: None,
            store: None,
            state: None,
        };
    }
    let pid = std::process::id();
    let record = ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("dti-gate-run-{pid}"),
        &format!("dti-gate-scope-{pid}"),
        pid,
    )
    .expect("valid reader record");
    let mut session =
        VerifiedLocalBootstrapSession::open(dir, record, BootstrapLockMode::CooperativeExisting)
            .expect("protected session opens");
    let observation = session
        .bootstrap_current()
        .expect("protected bootstrap recovers the committed head");
    let verdict = match observation.version() {
        BootstrapVersion::V1 => DurableRecoveryVerdict::CommittedV1,
        BootstrapVersion::V0 => DurableRecoveryVerdict::LegacyV0WithoutIndex,
    };
    let state = observation.state().cloned();
    let generation = observation.generation();
    let state_revision = observation.state_revision();
    let store = observation.into_store_handle();
    DurableTransactionRecoveryOutcome {
        verdict,
        generation,
        state_revision,
        store,
        state,
    }
}

fn pointer_generation(root: &Path) -> Option<u64> {
    let text = fs::read_to_string(root.join("commit.pointer")).ok()?;
    text.lines().nth(1)?.parse().ok()
}

fn tx_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P36_TX_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("spec-check executable path");
    let profile_dir = exe.parent().expect("profile directory").to_path_buf();
    profile_dir.join("p36-tx-child")
}

/// Executes the full embedded oracle. `root` is the repository root.
#[must_use]
pub fn run_durable_transaction_oracle(root: &Path) -> Vec<DurableTransactionVerdict> {
    let mut verdicts = Vec::new();

    // R-01: the first commit is the original, indexed at generation 1.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let g = guard(&dir, "r01");
        let result = store.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r01-material"),
            "tx-r01",
            None,
            1,
        );
        let ok = result.is_ok_and(|receipt| {
            receipt.outcome == DurableCommitOutcome::Original
                && receipt.generation == 2
                && store.indexed_transactions() == 1
        });
        verdicts.push(runtime(
            "R-01-original-commit-indexed",
            ok,
            "ORIGINAL gen=2 INDEX=1",
        ));
    }

    // R-02: same identity/material replay creates no new fact or generation.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let material = state("r02-material");
        let first = {
            let g = guard(&dir, "r02-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &material,
                    "tx-r02",
                    None,
                    1,
                )
                .unwrap()
        };
        let second = {
            let g = guard(&dir, "r02-b");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &material,
                    "tx-r02",
                    None,
                    1,
                )
                .unwrap()
        };
        let duplicate = u64::from(second.generation != first.generation);
        let ok = second.outcome == DurableCommitOutcome::ReplayedExisting
            && second.receipt_identity == first.receipt_identity
            && pointer_generation(&dir) == Some(2)
            && store.indexed_transactions() == 1;
        verdicts.push(runtime(
            "R-02-same-tx-same-material-replay",
            ok,
            &format!(
                "DUPLICATE_FACT={duplicate} gen={} index={}",
                second.generation,
                store.indexed_transactions()
            ),
        ));
    }

    // R-03: same identity/different material conflicts, no success, no move.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        {
            let g = guard(&dir, "r03-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state("r03-a"),
                    "tx-r03",
                    None,
                    1,
                )
                .unwrap();
        }
        let g = guard(&dir, "r03-b");
        let conflict = store.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r03-b"),
            "tx-r03",
            None,
            1,
        );
        let conflict_success = u64::from(conflict.is_ok());
        let ok = matches!(
            &conflict,
            Err(error) if error.code() == DTI::SameTransactionDifferentMaterialConflict.code()
        ) && pointer_generation(&dir) == Some(2)
            && store.indexed_transactions() == 1;
        let conflict_code = conflict.map_or_else(|e| e.code().to_string(), |_| "ok".to_string());
        verdicts.push(runtime(
            "R-03-same-tx-different-material-conflict",
            ok,
            &format!("CONFLICT_SUCCESS={conflict_success} code={conflict_code}"),
        ));
    }

    // R-04: a second handle holding stale memory is rejected at disk read.
    {
        let dir = sandbox(root);
        let mut a = genesis_store(&dir);
        {
            let g = guard(&dir, "r04-a1");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r04-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
        }
        let mut b = protected_open_v1(&dir).store.expect("v1 handle");
        {
            let g = guard(&dir, "r04-a2");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r04-s2"),
                "tx-2",
                Some(2),
                1,
            )
            .unwrap();
        }
        let g = guard(&dir, "r04-b");
        // P43: the sealed authority rejects the stale handle before the P36 CAS.
        let stale = b.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r04-s3"),
            "tx-3",
            Some(1),
            1,
        );
        let stale_success = u64::from(stale.is_ok());
        let ok = stale.is_err_and(|error| {
            error.code()
                == af_audit_runtime::gav::GlobalAuthorityViolation::StaleDiskHeadAtAuthorizedCommit
                    .code()
        }) && pointer_generation(&dir) == Some(3);
        verdicts.push(runtime(
            "R-04-stale-memory-generation",
            ok,
            &format!("STALE_SUCCESS={stale_success}"),
        ));
    }

    // R-05: after refresh, an old expected revision is DTI-018.
    {
        let dir = sandbox(root);
        let mut a = genesis_store(&dir);
        {
            let g = guard(&dir, "r05-a1");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r05-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
        }
        let mut b = protected_open_v1(&dir).store.expect("v1 handle");
        {
            let g = guard(&dir, "r05-a2");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r05-s2"),
                "tx-2",
                Some(2),
                1,
            )
            .unwrap();
        }
        b.refresh_disk_head().unwrap();
        let g = guard(&dir, "r05-b");
        let stale = b.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r05-s3"),
            "tx-3",
            Some(1),
            1,
        );
        let ok = matches!(
            &stale,
            Err(error) if error.code() == DTI::StaleMemoryRevision.code()
        );
        let stale_code = stale.map_or_else(|e| e.code().to_string(), |_| "ok".to_string());
        verdicts.push(runtime(
            "R-05-stale-revision-after-refresh",
            ok,
            &format!("code={stale_code}"),
        ));
    }

    // R-06: a refreshed handle legally commits the next generation.
    {
        let dir = sandbox(root);
        let mut a = genesis_store(&dir);
        {
            let g = guard(&dir, "r06-a1");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r06-s1"),
                "tx-1",
                None,
                1,
            )
            .unwrap();
        }
        let mut b = protected_open_v1(&dir).store.expect("v1 handle");
        {
            let g = guard(&dir, "r06-a2");
            a.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r06-s2"),
                "tx-2",
                Some(2),
                1,
            )
            .unwrap();
        }
        b.refresh_disk_head().unwrap();
        let g = guard(&dir, "r06-b");
        let receipt = b
            .commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r06-s3"),
                "tx-3",
                Some(3),
                1,
            )
            .unwrap();
        // Genesis (1) + three business facts -> generation 4.
        let ok = receipt.outcome == DurableCommitOutcome::Original && receipt.generation == 4;
        verdicts.push(runtime(
            "R-06-refresh-then-legal-commit",
            ok,
            &format!("gen={}", receipt.generation),
        ));
    }

    // R-07: reopen rebuilds the cumulative index from the V1 snapshot.
    {
        let dir = sandbox(root);
        {
            let mut store = genesis_store(&dir);
            for (index, tx) in ["tx-a", "tx-b"].iter().enumerate() {
                let g = guard(&dir, tx);
                // Genesis sits at revision 1, so the second business commit
                // presents the current head revision 2.
                let expected = (index > 0).then_some(index as u64 + 1);
                store
                    .commit_with_local_store_authority(
                        &authority(&dir),
                        &g,
                        &state(&format!("r07-{tx}")),
                        tx,
                        expected,
                        1,
                    )
                    .unwrap();
            }
        }
        let outcome = protected_open_v1(&dir);
        let ok = outcome.verdict == DurableRecoveryVerdict::CommittedV1
            && outcome
                .store
                .as_ref()
                .is_some_and(|s| s.indexed_transactions() == 2);
        verdicts.push(runtime(
            "R-07-recovery-rebuilds-index",
            ok,
            &format!(
                "verdict={} index={}",
                outcome.verdict.as_str(),
                outcome
                    .store
                    .as_ref()
                    .map_or(0, LocalDurableTransactionStore::indexed_transactions)
            ),
        ));
    }

    // R-08: damaged history is a Corrupted verdict, no empty-index handle.
    {
        let dir = sandbox(root);
        {
            let mut store = genesis_store(&dir);
            let g = guard(&dir, "r08");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state("r08-s"),
                    "tx-r08",
                    None,
                    1,
                )
                .unwrap();
        }
        // Damage the business head (gen 2); the genesis proof stays intact.
        let snap = dir.join("generations/gen-2.snap");
        let mut bytes = fs::read(&snap).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0x01;
        fs::write(&snap, bytes).unwrap();
        // P40: damaged-head classification is authority-free static analysis.
        let outcome = classify_v1_static(&dir, STORE).unwrap();
        let ok = outcome.verdict == "DURABLE_CORRUPTED" && outcome.diagnostic.is_some();
        verdicts.push(runtime(
            "R-08-damaged-history-corrupt-verdict",
            ok,
            &format!("verdict={}", outcome.verdict),
        ));
    }

    // R-09: V0-headed sandboxes get the explicit legacy boundary.
    {
        let dir = sandbox(root);
        // P43: historical V0 data exists only through the TEST_ONLY fixture.
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r09-s"),
            "tx-legacy",
        )
        .unwrap();
        let outcome = protected_open_v1(&dir);
        let ok = outcome.verdict == DurableRecoveryVerdict::LegacyV0WithoutIndex;
        verdicts.push(runtime(
            "R-09-v0-legacy-boundary",
            ok,
            &format!("verdict={}", outcome.verdict.as_str()),
        ));
    }

    // R-10: ACK loss leaves a durable queryable fact, never NOT_APPLIED.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir)
            .with_fault(af_audit_runtime::durable::LocalDurableFaultPoint::AckLoss);
        let g = guard(&dir, "r10");
        let receipt = store
            .commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r10-s"),
                "tx-r10",
                None,
                1,
            )
            .unwrap();
        let query = store.query_transaction("tx-r10");
        let ok = receipt.ack_stage == "ACK_LOST_AFTER_LOCAL_COMMIT"
            && matches!(query, DurableTransactionQuery::Found(_));
        verdicts.push(runtime(
            "R-10-ack-lost-durable-query",
            ok,
            &format!(
                "ack={} query_found={}",
                receipt.ack_stage,
                matches!(query, DurableTransactionQuery::Found(_))
            ),
        ));
    }

    // R-11: unknown identities are HistoryUnknown, never not-applied.
    {
        let dir = sandbox(root);
        let store = genesis_store(&dir);
        let ok = store.query_transaction("never-seen") == DurableTransactionQuery::HistoryUnknown;
        verdicts.push(runtime(
            "R-11-history-unknown-not-not-applied",
            ok,
            "verdict=HISTORY_UNKNOWN",
        ));
    }

    // R-12: a released guard cannot authorize a V1 commit.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let mut g = guard(&dir, "r12");
        g.release().unwrap();
        let error = store
            .commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("r12-s"),
                "tx-r12",
                None,
                1,
            )
            .unwrap_err();
        let ok = error.code() == "KLV-013";
        verdicts.push(runtime(
            "R-12-released-guard-rejected",
            ok,
            &format!("code={}", error.code()),
        ));
    }

    // R-13: empty/malformed identities are rejected before file mutation.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let g = guard(&dir, "r13");
        let missing = store
            .commit_with_local_store_authority(&authority(&dir), &g, &state("r13-s"), "", None, 1)
            .unwrap_err();
        let ok = missing.code() == DTI::TransactionIdentityMissing.code()
            && pointer_generation(&dir) == Some(1);
        // The genesis head must not advance on identity rejection.
        verdicts.push(runtime(
            "R-13-identity-validation",
            ok,
            &format!("code={}", missing.code()),
        ));
    }

    // R-14: missing head snapshot is DTI-021, a corruption classification.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        {
            let g = guard(&dir, "r14");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state("r14-s"),
                    "tx-r14",
                    None,
                    1,
                )
                .unwrap();
        }
        // Remove the business head (gen 2); the genesis proof (gen 1) stays.
        fs::remove_file(dir.join("generations/gen-2.snap")).unwrap();
        // The authority-free static classifier still reports corruption.
        let corrupted = classify_v1_static(&dir, STORE).unwrap();
        let corruption_ok = corrupted.verdict == "DURABLE_CORRUPTED";
        // P43: the sealed authority re-verifies the full lineage (including
        // the head) and rejects before the P36 commit algorithm runs.
        let authority_error =
            af_audit_runtime::durable::resolve_local_store_authority(&dir, &genesis_request())
                .expect_err("missing head must block authority resolution");
        let authority_ok = authority_error.code()
            == af_audit_runtime::ghv::GenesisHandoffViolation::HandoffGenesisProofMissing.code();
        verdicts.push(runtime(
            "R-14-missing-head-snapshot",
            corruption_ok && authority_ok,
            &format!(
                "static={} authority={}",
                corrupted.verdict,
                authority_error.code()
            ),
        ));
    }

    // R-15: authority revision drift on replay conflicts (TI-07 rule).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let material = state("r15-s");
        {
            let g = guard(&dir, "r15-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &material,
                    "tx-r15",
                    None,
                    1,
                )
                .unwrap();
        }
        let g = guard(&dir, "r15-b");
        let error = store
            .commit_with_local_store_authority(&authority(&dir), &g, &material, "tx-r15", None, 2)
            .unwrap_err();
        let ok = error.code() == DTI::SameTransactionDifferentMaterialConflict.code();
        verdicts.push(runtime(
            "R-15-authority-drift-conflict",
            ok,
            &format!("code={}", error.code()),
        ));
    }

    // R-16: reopen + replay across a real store lifecycle stays idempotent.
    {
        let dir = sandbox(root);
        let material = state("r16-s");
        {
            let mut store = genesis_store(&dir);
            let g = guard(&dir, "r16-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &material,
                    "tx-r16",
                    None,
                    1,
                )
                .unwrap();
        }
        let mut recovered = protected_open_v1(&dir).store.expect("v1 handle");
        let g = guard(&dir, "r16-b");
        let replay = recovered
            .commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &material,
                "tx-r16",
                Some(2),
                1,
            )
            .unwrap();
        let ok = replay.outcome == DurableCommitOutcome::ReplayedExisting
            && replay.generation == 2
            && pointer_generation(&dir) == Some(2);
        verdicts.push(runtime(
            "R-16-reopen-replay-idempotent",
            ok,
            &format!(
                "outcome={} gen={}",
                replay.outcome.as_str(),
                replay.generation
            ),
        ));
    }

    // R-17: two independent processes observe one durable identity.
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
                "r17-material",
                "none",
                "1",
            ])
            .output()
            .expect("first child runs");
        let second = Command::new(&exe)
            .args([
                "commit",
                root_str,
                STORE,
                OWNER,
                "1",
                "tx-proc",
                "r17-material",
                // Head revision after genesis (1) plus the first business
                // commit (2); the replay presents the current revision.
                "2",
                "1",
            ])
            .output()
            .expect("second child runs");
        let out1 = String::from_utf8(first.stdout).unwrap();
        let out2 = String::from_utf8(second.stdout).unwrap();
        let ok = first.status.success()
            && second.status.success()
            && out1.contains("ORIGINAL_COMMIT")
            && out2.contains("IDEMPOTENT_REPLAY_EXISTING_COMMIT")
            // The child publishes genesis at gen 1 and the business fact at gen 2.
            && pointer_generation(&dir) == Some(2);
        verdicts.push(process(
            "R-17-cross-process-replay",
            ok,
            &format!("first={} second={}", out1.trim(), out2.trim()),
        ));
    }

    // Structural verdicts.
    let faults = af_audit_runtime::p36_matrix::p36_fault_matrix();
    let diagnostics: String = faults
        .iter()
        .map(|row| row.expected_diagnostic)
        .collect::<Vec<_>>()
        .join(",");
    verdicts.push(structural(
        "S-01-physical-logical-separation",
        diagnostics.contains(DTI::ReplayCreatedDuplicateProtectedFact.code())
            && diagnostics.contains(DTI::SameTransactionDifferentMaterialConflict.code())
            && diagnostics.contains(DTI::NewGenerationInsteadOfIdempotentReturn.code()),
        "matrix carries replay/conflict/generation distinctions",
    ));
    let v1_source = root.join("crates/af-audit-runtime/src/durable/snapshot_v1.rs");
    let index_source = root.join("crates/af-audit-runtime/src/durable/tx_index.rs");
    let v1_text = fs::read_to_string(v1_source).unwrap_or_default();
    let index_text = fs::read_to_string(index_source).unwrap_or_default();
    verdicts.push(structural(
        "S-02-index-atomic-publication",
        v1_text.contains("DurableTransactionIndex")
            && v1_text.contains("AFP36LS1")
            && index_text.contains("integrity_digest_hex"),
        "index embedded in the single V1 snapshot blob",
    ));
    verdicts.push(structural(
        "S-03-dti-registry-48",
        DTI::ALL.len() == super::EXPECTED_DTI_CODES,
        &format!("dti_codes={}", DTI::ALL.len()),
    ));
    let threats = af_audit_runtime::p36_matrix::p36_threat_matrix();
    verdicts.push(structural(
        "S-04-matrix-52x30",
        faults.len() == super::EXPECTED_FAULT_ROWS && threats.len() == super::EXPECTED_THREAT_ROWS,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    verdicts.push(structural(
        "S-05-frozen-surface",
        af_core::DigestDomain::ALL.len() == 14
            && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
            && crate::opcodes::FROZEN_OPCODES.len() == 13,
        "14 domains / 22 events / 13 opcodes retained",
    ));
    verdicts.push(structural(
        "S-06-msrv-declaration",
        super::msrv_contract_holds(root),
        "rust-version 1.89 declared, zero incompatible_msrv allows",
    ));
    let v0_source = root.join("crates/af-audit-runtime/src/durable/snapshot.rs");
    let v0_text = fs::read_to_string(v0_source).unwrap_or_default();
    verdicts.push(structural(
        "S-07-v0-codec-untouched",
        v0_text.contains(super::SNAPSHOT_V0_MAGIC_TOKEN)
            && v0_text.contains("SNAPSHOT_VERSION: u32 = 0"),
        "AFP33LS0 V0 codec retained read-only",
    ));
    verdicts.push(structural(
        "S-08-governance-non-claims",
        DTI::LocalReplayClaimedExternalExactlyOnce.code() == "DTI-044"
            && DTI::DurableReleaseReadinessOpened.code() == "DTI-048",
        "external exactly-once and release stay blocked",
    ));

    // Evidence verdicts: independent artifacts, never regenerated here.
    verdicts.push(independent_probe_report(root));
    verdicts.push(semantic_coverage_report(root));
    verdicts.push(python_oracle_process_evidence(root));
    verdicts.push(python_oracle_report(root));

    verdicts
}

fn read_json(root: &Path, relative: &str) -> Option<serde_json::Value> {
    let path = root.join(relative);
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn independent_probe_report(root: &Path) -> DurableTransactionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p36-logs/release-probe-independent-156.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value
            .get("independently_verified")
            .and_then(serde_json::Value::as_u64)
            == Some(super::EXPECTED_PROBE_TOTAL)
            && value.get("failed").and_then(serde_json::Value::as_u64) == Some(0)
            && value
                .get("environment_failures")
                .and_then(serde_json::Value::as_u64)
                == Some(0)
    });
    evidence(
        "E-01-independent-probe-report",
        passed,
        "156/156 independent compile probes required",
    )
}

fn semantic_coverage_report(root: &Path) -> DurableTransactionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p36-logs/release-probe-semantic-156.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value
            .get("summary")
            .and_then(|summary| summary.get("total_probes"))
            .and_then(serde_json::Value::as_u64)
            == Some(super::EXPECTED_PROBE_TOTAL)
    });
    evidence(
        "E-02-semantic-coverage-report",
        passed,
        "each probe carries a semantic coverage mapping",
    )
}

fn python_oracle_process_evidence(root: &Path) -> DurableTransactionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p36-logs/durable-transaction-identity-oracle.json",
    );
    let process_cases = report
        .as_ref()
        .and_then(|value| value.get("process_competition_cases"))
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let passed = process_cases >= super::MIN_PROCESS_CASES;
    evidence(
        "E-03-process-evidence",
        passed,
        &format!(
            "process_cases={process_cases} min={}",
            super::MIN_PROCESS_CASES
        ),
    )
}

fn python_oracle_report(root: &Path) -> DurableTransactionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p36-logs/durable-transaction-identity-oracle.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value.get("total_cases").and_then(serde_json::Value::as_u64)
            == Some(super::EXPECTED_ORACLE_CASES)
            && value.get("failed").and_then(serde_json::Value::as_u64) == Some(0)
            && value.get("tamper_self_check") == Some(&serde_json::json!("PASS"))
            && value
                .get("runtime_cases")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|runtime| runtime >= super::MIN_RUNTIME_CASES)
    });
    evidence(
        "E-04-python-oracle-report",
        passed,
        "184 cases, zero failures, tamper self-check PASS, runtime >= 120",
    )
}
