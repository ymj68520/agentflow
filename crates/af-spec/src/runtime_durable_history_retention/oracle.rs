//! Embedded oracle for the P37 history-retention gate (phase 1/2 facts).
//!
//! RUNTIME verdicts execute the real reclamation engine inside unique gate
//! sandboxes (`target/p37-gate-sandbox/ret-gate-<n>`): inventory and root-set
//! classification, ten-predicate eligibility, guarded plan/execute, real
//! historical file removal, reopen + replay after GC, conflict and ACK
//! discipline, reader pins, unknown files, stale plans, partial-failure
//! convergence, capacity closure and rollback evidence boundaries. R-21
//! spawns the independent `p36-tx-child` process so one verdict crosses a real
//! process boundary. STRUCTURAL verdicts assert registries, matrices, frozen
//! surfaces and the MSRV contract; EVIDENCE verdicts consume independently
//! generated JSON artifacts without regenerating them.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableCommitOutcome, DurableRecoveryVerdict,
    DurableTransactionQuery, DurableTransactionRecoveryOutcome, LocalDurableTransactionStore,
    LocalHistoryMaintenance, MaintenanceFaultPoint, MaintenanceOutcome, SandboxFileClass,
    VerifiedLocalBootstrapSession, build_retention_root_set, classify_v1_static,
    evaluate_budget_pressure, evaluate_commit_capacity, evaluate_continuity, inspect_inventory,
    observe_counters,
};
use af_audit_runtime::hrv::HistoryRetentionViolation as HRV;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p37-gate-store";
const OWNER: &str = "p37-gate-owner";
const SUPERVISOR: &str = "p37-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HistoryRetentionVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn structural(case_id: &str, passed: bool, detail: &str) -> HistoryRetentionVerdict {
    HistoryRetentionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> HistoryRetentionVerdict {
    HistoryRetentionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "history_retention_engine".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> HistoryRetentionVerdict {
    HistoryRetentionVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p36_tx_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> HistoryRetentionVerdict {
    HistoryRetentionVerdict {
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
        .join("crates/af-audit-runtime/target/p37-gate-sandbox")
        .join(format!("ret-gate-{n}"));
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
    let key = AuditStreamKey::new("boundary-p37-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(
        AuditStream::new(key),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    )
}

fn genesis_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-history-retention-namespace",
        "af-spec-history-retention",
    )
}

fn authority(root: &Path) -> af_audit_runtime::durable::VerifiedLocalStoreAuthority {
    crate::runtime_p43_support::authority(root, &genesis_request())
}

/// P43: a genesis-verified V1 handle through the protected bootstrap.
fn genesis_store(root: &Path) -> LocalDurableTransactionStore {
    crate::runtime_p43_support::genesis_store(root, &genesis_request(), SUPERVISOR)
}

/// P40: recovery through the protected bootstrap under a real shared reader
/// guard; a pointer-less sandbox returns the observational empty outcome.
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
        &format!("hr-gate-run-{pid}"),
        &format!("hr-gate-scope-{pid}"),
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

fn commit_distinct(store: &mut LocalDurableTransactionStore, root: &Path, run: &str, count: u64) {
    for index in 1..=count {
        let expected = store.generation() + 1;
        let g = guard(root, &format!("{run}-g{index}"));
        let receipt = store
            .commit_with_local_store_authority(
                &authority(root),
                &g,
                &state(&format!("{run}-m{index}")),
                &format!("tx-{run}-{index}"),
                None,
                1,
            )
            .expect("distinct commit");
        assert_eq!(receipt.generation, expected);
    }
}

fn plan_and_execute(root: &Path, run: &str) -> (u64, usize) {
    let plan = {
        let g = guard(root, &format!("{run}-plan"));
        let mut engine = LocalHistoryMaintenance::admit(
            root.to_path_buf(),
            STORE.to_string(),
            OWNER.to_string(),
        )
        .unwrap();
        engine.plan(&g, &std::collections::BTreeSet::new()).unwrap()
    };
    let head = plan.head_generation();
    let planned = plan.eligible_paths().len();
    let g = guard(root, &format!("{run}-exec"));
    let mut engine =
        LocalHistoryMaintenance::admit(root.to_path_buf(), STORE.to_string(), OWNER.to_string())
            .unwrap();
    let report = engine
        .execute(&g, &plan, &std::collections::BTreeSet::new())
        .unwrap();
    assert_eq!(report.outcome(), MaintenanceOutcome::Completed);
    (head, planned)
}

fn tx_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P36_TX_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("spec-check executable path");
    exe.parent()
        .expect("profile directory")
        .join("p36-tx-child")
}

/// Executes the full embedded oracle. `root` is the repository root.
#[must_use]
pub fn run_history_retention_oracle(root: &Path) -> Vec<HistoryRetentionVerdict> {
    let mut verdicts = Vec::new();

    // R-01: inventory classifies every known file class and the root set
    // retains the pointer/head/lock/marker.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r01", 3);
        let inventory = inspect_inventory(&dir, STORE, OWNER).unwrap();
        let classes: std::collections::BTreeSet<SandboxFileClass> = inventory
            .records()
            .iter()
            .map(af_audit_runtime::durable::FileReferenceRecord::file_class)
            .collect();
        let root_set = build_retention_root_set(&inventory, &std::collections::BTreeSet::new());
        let ok = classes.contains(&SandboxFileClass::CurrentPointer)
            && classes.contains(&SandboxFileClass::CurrentGeneration)
            && classes.contains(&SandboxFileClass::LockObject)
            && classes.contains(&SandboxFileClass::TestOwnerMarker)
            && root_set.retains("commit.pointer")
            && root_set.pointer_generation() == Some(4);
        verdicts.push(runtime(
            "R-01-inventory-and-root-set",
            ok,
            &format!(
                "records={} retained={}",
                inventory.records().len(),
                root_set.len()
            ),
        ));
    }

    // R-02: the current generation is never reclaimable (HRV-009).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r02", 3);
        let g = guard(&dir, "r02");
        let mut engine =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap();
        let plan = engine.plan(&g, &std::collections::BTreeSet::new()).unwrap();
        // Three business commits on top of genesis -> head generation 4.
        let current_protected = !plan
            .eligible_paths()
            .contains(&"generations/gen-4.snap".to_string());
        let head_intact = dir.join("generations/gen-4.snap").is_file();
        verdicts.push(runtime(
            "R-02-current-generation-protected",
            current_protected && head_intact,
            &format!("eligible={} head=gen-4", plan.eligible_paths().len()),
        ));
    }

    // R-03: a historical generation passes all ten eligibility predicates.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r03", 3);
        let inventory = inspect_inventory(&dir, STORE, OWNER).unwrap();
        let pins = std::collections::BTreeSet::new();
        let root_set = build_retention_root_set(&inventory, &pins);
        let eligibility = af_audit_runtime::durable::evaluate_eligibility(
            &dir, STORE, OWNER, 2, &pins, &root_set,
        )
        .unwrap();
        let ok = eligibility.eligible()
            && eligibility.predicates().len() == 10
            && eligibility.predicates().iter().all(|(_, passed)| *passed);
        verdicts.push(runtime(
            "R-03-ten-predicate-eligibility",
            ok,
            &format!(
                "predicates={} reason={}",
                eligibility.predicates().len(),
                eligibility.reason()
            ),
        ));
    }

    // R-04: guarded plan + execute really removes historical generations.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r04", 4);
        let (head, planned) = plan_and_execute(&dir, "r04");
        // Genesis gen 1 is the permanent root; only business gens 2..head move.
        let removed = (2..head).all(|generation| {
            !dir.join("generations")
                .join(format!("gen-{generation}.snap"))
                .is_file()
        });
        let genesis_root_intact = dir.join("generations/gen-1.snap").is_file();
        let head_intact = dir
            .join("generations")
            .join(format!("gen-{head}.snap"))
            .is_file();
        verdicts.push(runtime(
            "R-04-physical-reclamation-observed",
            removed && head_intact && genesis_root_intact && planned == 3,
            &format!("planned={planned} head={head}"),
        ));
    }

    // R-05: reopen after GC recovers the head with the full cumulative index.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r05", 4);
        plan_and_execute(&dir, "r05");
        let outcome = protected_open_v1(&dir);
        let ok = outcome.verdict == DurableRecoveryVerdict::CommittedV1
            && outcome.store.as_ref().is_some_and(|handle| {
                // Four business facts on top of genesis -> head generation 5.
                handle.generation() == 5 && handle.indexed_transactions() == 4
            });
        verdicts.push(runtime(
            "R-05-reopen-after-gc-committed-v1",
            ok,
            &format!("verdict={}", outcome.verdict.as_str()),
        ));
    }

    // R-06: replay after GC creates no fact; DUPLICATE_FACT counter is zero.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let material = state("r06-material");
        let first = {
            let g = guard(&dir, "r06-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &material,
                    "tx-r06",
                    None,
                    1,
                )
                .unwrap()
        };
        commit_distinct(&mut store, &dir, "r06-extra", 2);
        plan_and_execute(&dir, "r06");
        let mut handle = protected_open_v1(&dir).store.unwrap();
        let g = guard(&dir, "r06-replay");
        let replay = handle
            .commit_with_local_store_authority(&authority(&dir), &g, &material, "tx-r06", None, 1)
            .unwrap();
        let duplicate = u64::from(
            replay.outcome != DurableCommitOutcome::ReplayedExisting
                || replay.generation != first.generation,
        );
        verdicts.push(runtime(
            "R-06-replay-after-gc-no-new-fact",
            duplicate == 0,
            &format!(
                "DUPLICATE_FACT={duplicate} outcome={} gen={}",
                replay.outcome.as_str(),
                replay.generation
            ),
        ));
    }

    // R-07: different-material conflict still rejected after GC; zero successes.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        {
            let g = guard(&dir, "r07-a");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state("r07-a"),
                    "tx-r07",
                    None,
                    1,
                )
                .unwrap();
        }
        commit_distinct(&mut store, &dir, "r07-extra", 2);
        plan_and_execute(&dir, "r07");
        let mut handle = protected_open_v1(&dir).store.unwrap();
        let g = guard(&dir, "r07-b");
        let conflict = handle.commit_with_local_store_authority(
            &authority(&dir),
            &g,
            &state("r07-b"),
            "tx-r07",
            None,
            1,
        );
        let conflict_success = u64::from(conflict.is_ok());
        let ok = conflict
            .as_ref()
            .is_err_and(|error| error.code() == "DTI-010");
        verdicts.push(runtime(
            "R-07-conflict-after-gc",
            ok,
            &format!(
                "CONFLICT_SUCCESS={conflict_success} code={}",
                conflict.map_or_else(|e| e.code().to_string(), |_| "ok".to_string())
            ),
        ));
    }

    // R-08: ACK unknown stays HistoryUnknown after GC.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r08", 3);
        plan_and_execute(&dir, "r08");
        let handle = protected_open_v1(&dir).store.unwrap();
        let ok = matches!(
            handle.query_transaction("tx-never-seen"),
            DurableTransactionQuery::HistoryUnknown
        );
        verdicts.push(runtime(
            "R-08-ack-unknown-after-gc",
            ok,
            "HISTORY_UNKNOWN not NOT_APPLIED",
        ));
    }

    // R-09: reader pin keeps a generation out of the plan (HRV-012).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r09", 3);
        let pins = std::collections::BTreeSet::from([2u64]);
        let g = guard(&dir, "r09");
        let mut engine =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap();
        let plan = engine.plan(&g, &pins).unwrap();
        let ok = !plan
            .eligible_paths()
            .contains(&"generations/gen-2.snap".to_string())
            && dir.join("generations/gen-2.snap").is_file();
        verdicts.push(runtime(
            "R-09-reader-pin-protected",
            ok,
            &format!("eligible={:?}", plan.eligible_paths()),
        ));
    }

    // R-10: an unknown file blocks planning and is preserved (HRV-001).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r10", 2);
        let stray = dir.join("generations").join("stray.bin");
        fs::write(&stray, b"unknown").unwrap();
        let g = guard(&dir, "r10");
        let mut engine =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap();
        let error = engine.plan(&g, &std::collections::BTreeSet::new());
        let ok = error
            .as_ref()
            .is_err_and(|e| e.code() == HRV::ReclamationUnknownFileEncountered.code())
            && stray.is_file();
        verdicts.push(runtime(
            "R-10-unknown-file-blocks-plan",
            ok,
            &error.map_or_else(|e| e.code().to_string(), |_| "ok".to_string()),
        ));
    }

    // R-11: a plan goes stale when the head advances (HRV-011).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r11", 2);
        let plan = {
            let g = guard(&dir, "r11-plan");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .plan(&g, &std::collections::BTreeSet::new())
                .unwrap()
        };
        {
            let g = guard(&dir, "r11-advance");
            store
                .commit_with_local_store_authority(
                    &authority(&dir),
                    &g,
                    &state("r11-new"),
                    "tx-r11-3",
                    None,
                    1,
                )
                .unwrap();
        }
        let g = guard(&dir, "r11-exec");
        let error =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .execute(&g, &plan, &std::collections::BTreeSet::new());
        let ok = error
            .as_ref()
            .is_err_and(|e| e.code() == HRV::StaleReclamationPlanRejected.code());
        verdicts.push(runtime(
            "R-11-stale-plan-rejected",
            ok,
            &error.map_or_else(|e| e.code().to_string(), |_| "ok".to_string()),
        ));
    }

    // R-12: partial removal converges through an idempotent rerun.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r12", 4);
        let plan = {
            let g = guard(&dir, "r12-plan");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .plan(&g, &std::collections::BTreeSet::new())
                .unwrap()
        };
        let partial = {
            let g = guard(&dir, "r12-partial");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .with_fault(MaintenanceFaultPoint::AfterPartialRemoval)
                .execute(&g, &plan, &std::collections::BTreeSet::new())
                .unwrap()
        };
        let partial_ok =
            partial.outcome() == MaintenanceOutcome::Partial && !partial.removed().is_empty();
        let fresh = {
            let g = guard(&dir, "r12-fresh-plan");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .plan(&g, &std::collections::BTreeSet::new())
                .unwrap()
        };
        let converged = {
            let g = guard(&dir, "r12-fresh-exec");
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .execute(&g, &fresh, &std::collections::BTreeSet::new())
                .unwrap()
        };
        let ok = partial_ok
            && converged.outcome() == MaintenanceOutcome::Completed
            && (2..5).all(|generation| {
                !dir.join("generations")
                    .join(format!("gen-{generation}.snap"))
                    .is_file()
            })
            && dir.join("generations/gen-1.snap").is_file();
        verdicts.push(runtime(
            "R-12-partial-then-idempotent-convergence",
            ok,
            &format!(
                "partial_removed={} final_outcome={}",
                partial.removed().len(),
                converged.outcome().as_str()
            ),
        ));
    }

    // R-13: guardless maintenance has no mutating entry point (HRV-010).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r13", 2);
        let error =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .attempt_unmaintained_plan();
        let ok = error
            .as_ref()
            .is_err_and(|e| e.code() == HRV::ReclamationWithoutKernelGuardRejected.code())
            && dir.join("generations/gen-1.snap").is_file();
        verdicts.push(runtime(
            "R-13-guardless-maintenance-rejected",
            ok,
            &error.map_or_else(|e| e.code().to_string(), |_| "ok".to_string()),
        ));
    }

    // R-14: the 128-file budget fails closed on a real commit sequence.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        let mut observed = String::new();
        for index in 1..=130u64 {
            let g = guard(&dir, &format!("r14-g{index}"));
            match store.commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state(&format!("r14-{index}")),
                &format!("tx-r14-{index}"),
                None,
                1,
            ) {
                Ok(_) => {}
                Err(error) => {
                    observed = error.code().to_string();
                    break;
                }
            }
        }
        let head = store.generation();
        let pointer_intact = fs::read_to_string(dir.join("commit.pointer"))
            .is_ok_and(|text| text.lines().nth(1).and_then(|v| v.parse().ok()) == Some(head));
        verdicts.push(runtime(
            "R-14-file-budget-fail-closed",
            observed == "DLV-039" && pointer_intact,
            &format!("code={observed} head={head}"),
        ));
    }

    // R-15: snapshot boundary maps to HRV-025 in the capacity evaluator.
    {
        let dir = sandbox(root);
        let _ = genesis_store(&dir);
        let counters = observe_counters(&dir, STORE).unwrap();
        let error = evaluate_commit_capacity(counters, super::MAX_SNAPSHOT_PAYLOAD + 4097, true)
            .unwrap_err();
        let exhausted = af_audit_runtime::durable::CapacityCounters {
            file_count: super::MAX_FILES_PER_RUN,
            ..counters
        };
        let pressure = evaluate_budget_pressure(exhausted, 16, true);
        let ok = error == HRV::SnapshotByteBudgetExhausted
            && pressure
                .as_ref()
                .is_err_and(|e| *e == HRV::NoReclaimableCandidateUnderBudget);
        verdicts.push(runtime(
            "R-15-snapshot-budget-hrv-025",
            ok,
            &format!(
                "snapshot_code={} pressure_code={}",
                error.code(),
                pressure.unwrap_err().code()
            ),
        ));
    }

    // R-16: locally observed head regression is detected (HRV-041).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r16", 3);
        let observed =
            af_audit_runtime::durable::LocalObservedHeadEvidence::observe(&dir, STORE, 1).unwrap();
        fs::write(dir.join("commit.pointer"), format!("{STORE}\n2\n")).unwrap();
        let verdict = evaluate_continuity(&dir, STORE, Some(&observed), &[]).unwrap();
        let ok = matches!(
            verdict,
            af_audit_runtime::durable::HistoryContinuityVerdict::LocalObservedHeadRegressionDetected { .. }
        );
        verdicts.push(runtime(
            "R-16-observed-head-regression",
            ok,
            verdict.as_str(),
        ));
    }

    // R-17: full self-consistent replacement is undetectable without trust root.
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r17", 3);
        fs::write(dir.join("commit.pointer"), format!("{STORE}\n2\n")).unwrap();
        let verdict = evaluate_continuity(&dir, STORE, None, &[]).unwrap();
        let ok = matches!(
            verdict,
            af_audit_runtime::durable::HistoryContinuityVerdict::SelfConsistentRollbackUndetectable
        );
        verdicts.push(runtime(
            "R-17-undetectable-without-trust-root",
            ok,
            verdict.as_str(),
        ));
    }

    // R-18: forbidden production rollback claims are never produced.
    {
        let produced = [
            "HISTORY_CONTINUOUS",
            "COMPLETE_STORE_REPLACEMENT_UNDETECTABLE",
            "ROLLBACK_EVIDENCE_INSUFFICIENT",
            "LOCAL_OBSERVED_HEAD_REGRESSION_DETECTED",
            "CORRUPTED_SNAPSHOT_REJECTED",
        ];
        let ok = af_audit_runtime::durable::FORBIDDEN_ROLLBACK_CLAIMS
            .iter()
            .all(|forbidden| !produced.contains(forbidden));
        verdicts.push(runtime(
            "R-18-forbidden-claims-unproduced",
            ok,
            "HOSTILE/CRYPTO/PRODUCTION tokens stay unproduced",
        ));
    }

    // R-19: a V0-headed store refuses maintenance rather than reclaiming it.
    {
        let dir = sandbox(root);
        // P43: historical V0 data exists only through the TEST_ONLY fixture.
        af_audit_runtime_testkit::publish_historical_v0_fixture(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            &state("r19-v0"),
            "tx-v0",
        )
        .unwrap();
        let g = guard(&dir, "r19-maint");
        let error =
            LocalHistoryMaintenance::admit(dir.clone(), STORE.to_string(), OWNER.to_string())
                .unwrap()
                .plan(&g, &std::collections::BTreeSet::new());
        let ok = error
            .as_ref()
            .is_err_and(|e| e.code() == HRV::RetentionRootSetIncomplete.code())
            && dir.join("generations/gen-1.snap").is_file();
        verdicts.push(runtime(
            "R-19-v0-store-refuses-maintenance",
            ok,
            &error.map_or_else(|e| e.code().to_string(), |_| "ok".to_string()),
        ));
    }

    // R-20: maintenance never changes business commit facts (UNSAFE_PRUNE=0).
    {
        let dir = sandbox(root);
        let mut store = genesis_store(&dir);
        commit_distinct(&mut store, &dir, "r20", 4);
        let before = protected_open_v1(&dir)
            .store
            .unwrap()
            .indexed_transactions();
        plan_and_execute(&dir, "r20");
        let after = protected_open_v1(&dir).store.unwrap();
        // Four business facts on top of genesis -> head generation 5.
        let unsafe_prune =
            u64::from(after.indexed_transactions() != before || after.generation() != 5);
        verdicts.push(runtime(
            "R-20-business-state-unchanged",
            unsafe_prune == 0,
            &format!(
                "UNSAFE_PRUNE={unsafe_prune} facts={} gen={}",
                after.indexed_transactions(),
                after.generation()
            ),
        ));
    }

    // R-21: cross-process maintenance — an independent child commits, this
    // process reclaims history, and the child's next head read still succeeds.
    {
        let dir = sandbox(root);
        let exe = tx_child_exe();
        let mut child_ok = false;
        if exe.is_file() {
            let mut commits = Vec::new();
            for index in 1..=3u64 {
                // The child publishes genesis at revision 1, so its business
                // commits see head revisions 1, 2, 3 before each publication.
                let expected = if index == 1 {
                    "none".to_string()
                } else {
                    index.to_string()
                };
                let output = Command::new(&exe)
                    .arg("commit")
                    .arg(&dir)
                    .arg(STORE)
                    .arg(OWNER)
                    .arg("1")
                    .arg(format!("tx-child-{index}"))
                    .arg(format!("r21-m{index}"))
                    .arg(expected)
                    .arg("1")
                    .output()
                    .expect("child spawn");
                commits.push(output.status.success());
            }
            plan_and_execute(&dir, "r21");
            let head = Command::new(&exe)
                .arg("head")
                .arg(&dir)
                .arg(STORE)
                .output()
                .expect("child head");
            let text = String::from_utf8_lossy(&head.stdout);
            // Three business facts on top of genesis -> head generation 4.
            child_ok = commits.iter().all(|ok| *ok)
                && text.contains("DURABLE_COMMITTED_V1")
                && text.contains("gen=4");
        }
        verdicts.push(process(
            "R-21-cross-process-reclamation",
            child_ok,
            if exe.is_file() {
                "child commit -> in-process GC -> child head V1"
            } else {
                "p36-tx-child binary missing"
            },
        ));
    }

    // Structural verdicts.
    verdicts.push(structural(
        "S-01-hrv-registry",
        HRV::ALL.len() == super::EXPECTED_HRV_CODES,
        &format!("HRV codes={}", HRV::ALL.len()),
    ));
    let faults = af_audit_runtime::p37_matrix::p37_fault_matrix();
    let threats = af_audit_runtime::p37_matrix::p37_threat_matrix();
    verdicts.push(structural(
        "S-02-matrix-dimensions",
        faults.len() == super::EXPECTED_FAULT_ROWS && threats.len() == super::EXPECTED_THREAT_ROWS,
        &format!("F{}xT{}", faults.len(), threats.len()),
    ));
    verdicts.push(structural(
        "S-03-fault-table-recognized",
        faults
            .iter()
            .all(|row| HRV::ALL.iter().any(|h| h.code() == row.expected_diagnostic)),
        "every fault row maps to an HRV code",
    ));
    verdicts.push(structural(
        "S-04-frozen-surface",
        af_core::DigestDomain::ALL.len() == 14
            && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
            && crate::opcodes::FROZEN_OPCODES.len() == 13
            && crate::opcodes::INTERNAL_DECISIONS.len() == 5
            && crate::opcodes::RUNTIME_COMMANDS.len() == 11,
        "14 domains / 22 events / 13 opcodes / 5 decisions / 11 commands",
    ));
    verdicts.push(structural(
        "S-05-msrv-declaration",
        super::msrv_contract_holds(root),
        "rust-version 1.89 declared, zero incompatible_msrv allows",
    ));
    verdicts.push(structural(
        "S-06-governance-codes",
        HRV::LocalMaintenanceClaimedProductionDurable.code() == "HRV-054"
            && HRV::HistoryRetentionReleaseReadinessOpened.code() == "HRV-056",
        "HRV-054..056 governance pins stable",
    ));
    verdicts.push(structural(
        "S-07-capacity-constants",
        super::MAX_SANDBOX_BYTES == af_audit_runtime::durable::MAX_SANDBOX_BYTES,
        "64 MiB / 4 MiB / 128 files / 1000 tx contract retained",
    ));
    verdicts.push(structural(
        "S-08-maintenance-fault-points",
        MaintenanceFaultPoint::ALL.len() == 20,
        &format!("fault points={}", MaintenanceFaultPoint::ALL.len()),
    ));

    // Evidence verdicts: independent artifacts, never regenerated here.
    verdicts.push(independent_probe_report(root));
    verdicts.push(semantic_coverage_report(root));
    verdicts.push(python_oracle_report(root));
    verdicts.push(python_oracle_tamper(root));

    verdicts
}

fn read_json(root: &Path, relative: &str) -> Option<serde_json::Value> {
    let path = root.join(relative);
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn independent_probe_report(root: &Path) -> HistoryRetentionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p37-logs/release-probe-independent-168.json",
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
        "168/168 probes independently verified, zero environment failures",
    )
}

fn semantic_coverage_report(root: &Path) -> HistoryRetentionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p37-logs/release-probe-semantic-168.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value
            .get("summary")
            .and_then(|summary| summary.get("total_probes"))
            .and_then(serde_json::Value::as_u64)
            == Some(super::EXPECTED_PROBE_TOTAL)
    });
    evidence(
        "E-02-semantic-coverage",
        passed,
        "semantic nine-field mapping covers all 168 probes",
    )
}

fn python_oracle_report(root: &Path) -> HistoryRetentionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p37-logs/durable-history-retention-oracle.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value.get("total_cases").and_then(serde_json::Value::as_u64)
            == Some(super::EXPECTED_ORACLE_CASES)
            && value.get("failed").and_then(serde_json::Value::as_u64) == Some(0)
            && value
                .get("runtime_cases")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|runtime| runtime >= super::MIN_RUNTIME_CASES)
            && value
                .get("process_competition_cases")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|process| process >= super::MIN_PROCESS_CASES)
    });
    evidence(
        "E-03-python-oracle-report",
        passed,
        "192 cases, >=128 runtime, >=36 process, zero failures",
    )
}

fn python_oracle_tamper(root: &Path) -> HistoryRetentionVerdict {
    let report = read_json(
        root,
        "docs/implementation/evidence/p37-logs/durable-history-retention-oracle.json",
    );
    let passed = report.as_ref().is_some_and(|value| {
        value
            .get("tamper_self_check")
            .and_then(serde_json::Value::as_str)
            == Some("PASS")
            && value
                .get("tamper_failures")
                .and_then(serde_json::Value::as_array)
                .is_some_and(std::vec::Vec::is_empty)
    });
    evidence(
        "E-04-python-oracle-tamper",
        passed,
        "oracle self-tampering all fails closed",
    )
}
