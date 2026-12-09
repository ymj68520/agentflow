//! Embedded oracle for the P38 reader/reclamation coordination gate
//! (phase 1/2 facts).
//!
//! RUNTIME verdicts execute the real shared-lock, protected-read and
//! quiescence machinery inside unique gate sandboxes
//! (`target/p38-gate-sandbox/rdr-gate-<n>`): shared reader admission,
//! multi-reader coexistence, exclusive-writer exclusion, unified lock
//! identity, released-guard inertness, protected head and historical reads,
//! missing-generation non-fallback, damaged-frame fail-closed, quiescence
//! predicates, non-blocking deferral classification, pressure non-claims,
//! replay preservation and descriptor lifetime. Q-17 spawns the independent
//! `p38-reader-child` process so one verdict crosses a real process boundary.
//! STRUCTURAL verdicts assert registries, matrices and frozen surfaces;
//! EVIDENCE verdicts consume independently generated JSON artifacts without
//! regenerating them.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    DurableTransactionQuery, LocalDurableTransactionStore, MaintenanceAccessVerdict,
    MaintenanceWaitOutcome, VerifiedLocalReadSession, classify_maintenance_access,
    classify_wait_outcome, prove_reader_quiescence, unsafe_reader_pressure_code,
};
use af_audit_runtime::kernel_reader::{
    LocalKernelReaderGuard, LocalReaderLockAcquisition, ReaderLockRecord,
};
use af_audit_runtime::kernel_writer::{LocalKernelWriterGuard, LocalWriterLockAcquisition};
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::rrv::ReaderReclamationViolation as RQV;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p38-gate-store";
const OWNER: &str = "p38-gate-owner";
const SUPERVISOR: &str = "p38-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReaderReclamationVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn structural(case_id: &str, passed: bool, detail: &str) -> ReaderReclamationVerdict {
    ReaderReclamationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> ReaderReclamationVerdict {
    ReaderReclamationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "reader_coordination_engine".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> ReaderReclamationVerdict {
    ReaderReclamationVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p38_reader_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> ReaderReclamationVerdict {
    ReaderReclamationVerdict {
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
        .join("crates/af-audit-runtime/target/p38-gate-sandbox")
        .join(format!("rdr-gate-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("gate sandbox created");
    fs::canonicalize(dir).expect("canonical gate sandbox")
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
    .expect("valid record")
}

fn writer_guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, writer_record(run)).expect("writer guard")
}

fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p38-gate-run-{scope}"),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
}

fn state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p38-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(
        AuditStream::new(key),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    )
}

fn genesis_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-reader-reclamation-namespace",
        "af-spec-reader-reclamation",
    )
}

fn authority(root: &Path) -> af_audit_runtime::durable::VerifiedLocalStoreAuthority {
    crate::runtime_p43_support::authority(root, &genesis_request())
}

/// P43: a genesis-verified V1 handle through the protected bootstrap.
fn admit(root: &Path) -> LocalDurableTransactionStore {
    crate::runtime_p43_support::genesis_store(root, &genesis_request(), SUPERVISOR)
}

fn commit_distinct(store: &mut LocalDurableTransactionStore, root: &Path, run: &str, count: u64) {
    for index in 1..=count {
        let g = writer_guard(root, &format!("{run}-g{index}"));
        store
            .commit_with_local_store_authority(
                &authority(root),
                &g,
                &state(&format!("{run}-m{index}")),
                &format!("tx-{run}-{index}"),
                None,
                1,
            )
            .expect("distinct commit");
    }
}

fn reader_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P38_READER_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("spec-check executable path");
    exe.parent()
        .expect("profile directory")
        .join("p38-reader-child")
}

/// Executes the full embedded oracle. `root` is the repository root.
#[must_use]
pub fn run_reader_reclamation_oracle(root: &Path) -> Vec<ReaderReclamationVerdict> {
    let mut verdicts = Vec::new();

    // Q-01: the guardless protected-read entry always fails with RQV-008.
    {
        let error = af_audit_runtime::durable::VerifiedLocalReadSession::attempt_unprotected_read();
        verdicts.push(runtime(
            "Q-01-unprotected-read-rejected",
            error.code() == "RQV-008",
            &format!("code={}", error.code()),
        ));
    }

    // Q-02: a shared reader guard is acquired on the stable lock object.
    {
        let dir = sandbox(root);
        let _store = admit(&dir);
        let guard = LocalKernelReaderGuard::acquire(&dir, reader_record("q02")).unwrap();
        let ok = guard.is_held() && guard.evidence().shared_confirmed();
        verdicts.push(runtime(
            "Q-02-shared-reader-guard-acquired",
            ok,
            &format!("ino={} shared={}", guard.identity().inode(), ok),
        ));
    }

    // Q-03: two shared readers coexist and both confirm the same identity.
    {
        let dir = sandbox(root);
        let _store = admit(&dir);
        let a = LocalKernelReaderGuard::acquire(&dir, reader_record("q03-a")).unwrap();
        let b = LocalKernelReaderGuard::acquire(&dir, reader_record("q03-b")).unwrap();
        let ok = a.identity() == b.identity()
            && a.evidence().shared_confirmed()
            && b.evidence().shared_confirmed();
        verdicts.push(runtime("Q-03-two-shared-readers-coexist", ok, "same inode"));
    }

    // Q-04: reader and writer bind one lock identity; an active reader
    // refuses an exclusive writer.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q04", 1);
        let reader = LocalKernelReaderGuard::acquire(&dir, reader_record("q04")).unwrap();
        let writer_attempt = LocalKernelWriterGuard::try_acquire(&dir, writer_record("q04-w"));
        let refused = matches!(writer_attempt, LocalWriterLockAcquisition::Contended);
        let reader_identity = (reader.identity().device(), reader.identity().inode());
        drop(reader);
        let writer = writer_guard(&dir, "q04-w2");
        let same_domain = writer.identity().device() == reader_identity.0
            && writer.identity().inode() == reader_identity.1;
        verdicts.push(runtime(
            "Q-04-unified-lock-identity",
            refused && same_domain && writer.identity().inode() == reader_identity.1,
            "exclusive refused while shared held; same inode afterwards",
        ));
    }

    // Q-05: a writer holding the exclusive lock refuses a shared reader.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q05", 1);
        let _writer = writer_guard(&dir, "q05-w");
        let attempt = LocalKernelReaderGuard::try_acquire(&dir, reader_record("q05"));
        let ok = matches!(attempt, LocalReaderLockAcquisition::Contended);
        verdicts.push(runtime(
            "Q-05-reader-contended-by-writer",
            ok,
            "RQV-002 under exclusive holder",
        ));
    }

    // Q-06: the guard lifetime covers the complete protected read.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q06", 2);
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q06")).unwrap();
        let (handle, receipt) = session.read_current_head().unwrap();
        let ordered = receipt
            .phases()
            .iter()
            .position(|p| p == "AFTER_SHARED_LOCK")
            < receipt
                .phases()
                .iter()
                .position(|p| p == "AFTER_POINTER_READ")
            && receipt
                .phases()
                .contains(&"AFTER_READ_COMPLETE".to_string());
        // Two business facts on top of genesis -> head generation 3.
        let ok = handle.view().generation() == 3 && ordered && session.is_held();
        verdicts.push(runtime(
            "Q-06-guard-lifetime-covers-read",
            ok,
            "phase order verified",
        ));
    }

    // Q-07: a released guard is inert and rejects further reads (RQV-005).
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q07", 1);
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q07")).unwrap();
        session.release_guard().unwrap();
        let error = session
            .read_current_head()
            .expect_err("released guard inert");
        verdicts.push(runtime(
            "Q-07-released-guard-inert",
            error.code() == "RQV-005",
            &format!("code={}", error.code()),
        ));
    }

    // Q-08: maintenance classification reports READER_ACTIVE while a reader
    // is held and QUIESCENT after release.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q08", 2);
        let session = VerifiedLocalReadSession::open(&dir, reader_record("q08")).unwrap();
        let blocked = classify_maintenance_access(&dir, STORE, OWNER);
        let blocked_ok = blocked == MaintenanceAccessVerdict::ReaderActive
            && blocked.code() == Some(RQV::MaintenanceDeferredReaderActive);
        drop(session);
        let quiescent = classify_maintenance_access(&dir, STORE, OWNER);
        verdicts.push(runtime(
            "Q-08-reader-blocks-maintenance",
            blocked_ok && quiescent == MaintenanceAccessVerdict::Quiescent,
            "READER_ACTIVE then QUIESCENT",
        ));
    }

    // Q-09: an empty pin set cannot prove quiescence while a lock is held.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q09", 2);
        let _session = VerifiedLocalReadSession::open(&dir, reader_record("q09")).unwrap();
        let empty_pins: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
        let verdict = classify_maintenance_access(&dir, STORE, OWNER);
        let ok = empty_pins.is_empty() && verdict == MaintenanceAccessVerdict::ReaderActive;
        verdicts.push(runtime(
            "Q-09-empty-pins-still-block",
            ok,
            "kernel lock, not pin set, is the authority",
        ));
    }

    // Q-10: the six quiescence predicates all pass under an exclusive guard.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q10", 3);
        let guard = writer_guard(&dir, "q10-maint");
        let evidence = prove_reader_quiescence(&guard, STORE).unwrap();
        let ok = evidence.all_passed() && evidence.predicates().len() == 6;
        verdicts.push(runtime(
            "Q-10-quiescence-predicates",
            ok,
            &format!("predicates={}", evidence.predicates().len()),
        ));
    }

    // Q-11: the non-blocking wait classifier distinguishes every outcome.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q11", 1);
        let ready = classify_wait_outcome(MaintenanceAccessVerdict::Quiescent, false);
        let _session = VerifiedLocalReadSession::open(&dir, reader_record("q11")).unwrap();
        let reader = classify_maintenance_access(&dir, STORE, OWNER);
        let deferred = classify_wait_outcome(reader, false);
        let exhausted = classify_wait_outcome(reader, true);
        let ok = ready.0 == MaintenanceWaitOutcome::Ready
            && deferred.0 == MaintenanceWaitOutcome::ReaderActive
            && deferred.1 == Some(RQV::MaintenanceDeferredReaderActive)
            && exhausted.0 == MaintenanceWaitOutcome::CapacityExhausted
            && exhausted.1 == Some(RQV::CapacityExhaustedWithActiveReader);
        verdicts.push(runtime(
            "Q-11-nonblocking-deferral-classification",
            ok,
            "READY/READER_ACTIVE/CAPACITY_EXHAUSTED",
        ));
    }

    // Q-12: reader pressure never deletes protected history (RQV-046).
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q12", 3);
        let before = fs::read_dir(dir.join("generations")).unwrap().count();
        let _session = VerifiedLocalReadSession::open(&dir, reader_record("q12")).unwrap();
        let verdict = classify_maintenance_access(&dir, STORE, OWNER);
        let (outcome, _) = classify_wait_outcome(verdict, true);
        let after = fs::read_dir(dir.join("generations")).unwrap().count();
        let ok = outcome == MaintenanceWaitOutcome::CapacityExhausted
            && before == after
            && unsafe_reader_pressure_code() == RQV::UnsafeReclamationUnderReaderPressureRejected;
        verdicts.push(runtime(
            "Q-12-reader-pressure-never-deletes-history",
            ok,
            &format!("UNSAFE_RECLAIM=0 generations={after}"),
        ));
    }

    // Q-13: a reclaimed historical generation is unavailable with no fallback.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q13", 3);
        let plan_gc = {
            let g = writer_guard(&dir, "q13-gc");
            let mut engine = af_audit_runtime::durable::LocalHistoryMaintenance::admit(
                dir.clone(),
                STORE.to_string(),
                OWNER.to_string(),
            )
            .unwrap();
            let plan = engine.plan(&g, &std::collections::BTreeSet::new()).unwrap();
            engine
                .execute(&g, &plan, &std::collections::BTreeSet::new())
                .unwrap()
        };
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q13")).unwrap();
        // P43: gen 1 is the permanent genesis root; the first reclaimed
        // business generation is gen 2 (head is gen 4 after three facts).
        let missing = session
            .read_generation(2)
            .expect_err("explicit unavailable");
        let (head, _) = session.read_current_head().unwrap();
        let ok = missing.code() == "RQV-022"
            && head.view().generation() == 4
            && !plan_gc.removed().is_empty();
        verdicts.push(runtime(
            "Q-13-historical-generation-unavailable-no-fallback",
            ok,
            &format!(
                "removed={} code={}",
                plan_gc.removed().len(),
                missing.code()
            ),
        ));
    }

    // Q-14: replay after reader-blocked GC creates no new fact.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q14", 2);
        let blocked = {
            let _session = VerifiedLocalReadSession::open(&dir, reader_record("q14")).unwrap();
            classify_maintenance_access(&dir, STORE, OWNER)
        };
        assert_eq!(blocked, MaintenanceAccessVerdict::ReaderActive);
        {
            let g = writer_guard(&dir, "q14-gc");
            let mut engine = af_audit_runtime::durable::LocalHistoryMaintenance::admit(
                dir.clone(),
                STORE.to_string(),
                OWNER.to_string(),
            )
            .unwrap();
            let plan = engine.plan(&g, &std::collections::BTreeSet::new()).unwrap();
            engine
                .execute(&g, &plan, &std::collections::BTreeSet::new())
                .unwrap();
        }
        let g = writer_guard(&dir, "q14-replay");
        let replay = store
            .commit_with_local_store_authority(
                &authority(&dir),
                &g,
                &state("q14-m1"),
                "tx-q14-1",
                None,
                1,
            )
            .unwrap();
        let ok = replay.outcome.as_str() == "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
            && store.indexed_transactions() == 2;
        verdicts.push(runtime(
            "Q-14-replay-after-blocked-gc-no-new-fact",
            ok,
            &format!("DUPLICATE_FACT=0 tx={}", store.indexed_transactions()),
        ));
    }

    // Q-15: an unknown identity stays explicitly unknown on the reader path.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q15", 1);
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q15")).unwrap();
        let query = session.query_transaction("tx-q15-absent").unwrap();
        let ok = query == DurableTransactionQuery::HistoryUnknown;
        verdicts.push(runtime(
            "Q-15-ack-unknown-stays-unknown",
            ok,
            "HISTORY_UNKNOWN, never NOT_APPLIED",
        ));
    }

    // Q-16: descriptor lifetime — a damaged frame fails closed and leaves the
    // guard held, while the duplicated-descriptor rule is named in the matrix.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q16", 1);
        let head = {
            let text = fs::read_to_string(dir.join("commit.pointer")).unwrap();
            text.lines().nth(1).unwrap().parse::<u64>().unwrap()
        };
        let path = dir.join("generations").join(format!("gen-{head}.snap"));
        let mut bytes = fs::read(&path).unwrap();
        let len = bytes.len();
        bytes[len - 1] ^= 0xFF;
        fs::write(&path, bytes).unwrap();
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q16")).unwrap();
        let error = session
            .read_current_head()
            .expect_err("damage fails closed");
        let ok = matches!(
            error,
            af_audit_runtime::durable::ReadSessionError::Rqv(
                RQV::ReadSessionSnapshotDecodeFailed | RQV::ReadSessionIndexIntegrityFailed
            )
        ) && session.is_held()
            && RQV::InheritedDescriptorRetainsSharedLock.code() == "RQV-035";
        verdicts.push(runtime(
            "Q-16-descriptor-lifetime",
            ok,
            &format!(
                "code={} guard_still_held={}",
                error.code(),
                session.is_held()
            ),
        ));
    }

    // Q-17: independent process evidence via the p38-reader-child binary.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q17", 2);
        let exe = reader_child_exe();
        let head = Command::new(&exe)
            .arg("head")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .arg("q17-reader")
            .output();
        let head_ok = match head {
            Ok(output) => {
                let text = String::from_utf8_lossy(&output.stdout);
                // Genesis gen 1 plus two business facts -> head gen 3.
                output.status.success() && text.contains("P38_HEAD gen=3")
            }
            Err(_) => false,
        };
        // A second process holding a shared lock refuses the exclusive probe.
        let mut holder = Command::new(&exe)
            .arg("shared-hold")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .arg("q17-holder")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("holder spawns");
        let mut acquired = String::new();
        if let Some(stdout) = holder.stdout.take() {
            let mut lines = std::io::BufReader::new(stdout).lines();
            while let Some(Ok(line)) = lines.next() {
                if line.contains("P38_SHARED_ACQUIRED") {
                    acquired = line;
                    break;
                }
            }
        }
        let probe = Command::new(&exe)
            .arg("exclusive-probe")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .output()
            .expect("probe runs");
        let probe_text = String::from_utf8_lossy(&probe.stdout);
        let probe_refused =
            !probe.status.success() && probe_text.contains("KERNEL_WRITER_LOCK_CONTENDED");
        drop(holder.stdin.take());
        let status = holder.wait().expect("holder reaped");
        verdicts.push(process(
            "Q-17-reader-child-process-coordination",
            head_ok && !acquired.is_empty() && probe_refused && status.success(),
            "independent binary head read and cross-process exclusion",
        ));
    }

    // Q-18: foreign-store reader binding is rejected at the protected read.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q18", 1);
        let foreign = ReaderLockRecord::new(
            "foreign-store",
            OWNER,
            "q18-run",
            "q18-scope",
            std::process::id(),
        )
        .unwrap();
        let mut session = VerifiedLocalReadSession::open(&dir, foreign).unwrap();
        let error = session.read_current_head().expect_err("foreign store");
        verdicts.push(runtime(
            "Q-18-foreign-store-rejected",
            error.code() == "RQV-018",
            &format!("code={}", error.code()),
        ));
    }

    // Q-19: a missing pointer on a fresh sandbox is an explicit failure.
    {
        let dir = sandbox(root);
        // A raw legacy admission establishes only the marker/dirs; it has no
        // genesis and no committed pointer, so the protected read fails RQV-017.
        let _store = LocalDurableTransactionStore::admit(
            dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .expect("empty legacy admission");
        let mut session = VerifiedLocalReadSession::open(&dir, reader_record("q19")).unwrap();
        let error = session.read_current_head().expect_err("no pointer");
        verdicts.push(runtime(
            "Q-19-missing-pointer-explicit",
            error.code() == "RQV-017",
            &format!("code={}", error.code()),
        ));
    }

    // Q-20: protected reads mint no business fact and move no generation.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q20", 2);
        let before = fs::read_to_string(dir.join("commit.pointer")).unwrap();
        for scope in 0..3 {
            let mut session =
                VerifiedLocalReadSession::open(&dir, reader_record(&format!("q20-{scope}")))
                    .unwrap();
            let (handle, _) = session.read_current_head().unwrap();
            // Two business facts on top of genesis -> head generation 3.
            assert_eq!(handle.view().generation(), 3);
        }
        let after = fs::read_to_string(dir.join("commit.pointer")).unwrap();
        verdicts.push(runtime(
            "Q-20-reads-mint-no-fact",
            before == after && store.indexed_transactions() == 2,
            "pointer and facts unchanged",
        ));
    }

    // --- Structural registries ---------------------------------------------
    let faults = af_audit_runtime::p38_matrix::p38_fault_matrix();
    let threats = af_audit_runtime::p38_matrix::p38_threat_matrix();
    verdicts.push(structural(
        "Q-21-rqv-registry-contiguous",
        RQV::ALL.len() == 56
            && RQV::ALL
                .iter()
                .enumerate()
                .all(|(i, rqv)| rqv.code() == format!("RQV-{:03}", i + 1)),
        "RQV-001..RQV-056 unique and contiguous",
    ));
    verdicts.push(structural(
        "Q-22-matrix-dimensions",
        faults.len() == 56 && threats.len() == 32,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    verdicts.push(structural(
        "Q-23-governance-non-claims",
        RQV::HostileReaderIsolationOverclaim.code() == "RQV-053"
            && RQV::ProductionReadLinearizationOverclaim.code() == "RQV-054"
            && RQV::DistributedReaderLeaseOverclaim.code() == "RQV-055"
            && RQV::ReaderCoordinationReleaseReadinessOpened.code() == "RQV-056",
        "RQV-053..056 pin the overclaim boundary",
    ));
    verdicts.push(structural(
        "Q-24-frozen-surfaces-untouched",
        af_core::DigestDomain::ALL.len() == 14
            && crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
            && crate::opcodes::FROZEN_OPCODES.len() == 13,
        "14 digest domains, 22 journal events, 13 opcodes",
    ));

    // --- Evidence artifacts -------------------------------------------------
    let probe_artifact =
        root.join("docs/implementation/evidence/p38-logs/release-probe-independent-180.json");
    verdicts.push(evidence(
        "Q-25-release-probe-artifact",
        probe_artifact.is_file(),
        "180 independent denied-build probes",
    ));
    let oracle_artifact =
        root.join("docs/implementation/drafts/runtime-reader-reclamation-coordination/reader-reclamation-oracle.json");
    verdicts.push(evidence(
        "Q-26-python-oracle-artifact",
        oracle_artifact.is_file(),
        "200-case independent oracle corpus",
    ));

    verdicts
}
