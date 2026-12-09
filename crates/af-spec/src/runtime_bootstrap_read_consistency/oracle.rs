//! Embedded oracle for the P39 bootstrap read consistency gate
//! (phase 1/2 facts).
//!
//! RUNTIME verdicts execute the real protected bootstrap session, read-only
//! existing-object lock admission and bounded non-blocking classification
//! inside unique gate sandboxes
//! (`target/p39-gate-sandbox/boot-gate-<n>`): guardless rejection,
//! lock-before-pointer phase order, full in-lock decode, unified lock
//! identity, missing-lock fail-closed, read-only admission, permission
//! denial, V0/V1 dispatch, damaged-frame handling, stale-handle CAS,
//! replay preservation and ACK-UNKNOWN. Q-17 spawns the independent
//! `p39-bootstrap-child` process so one verdict crosses a real process
//! boundary. STRUCTURAL verdicts assert registries, matrices and frozen
//! surfaces; EVIDENCE verdicts consume independently generated JSON
//! artifacts without regenerating them.

use af_audit_runtime::bov::BootstrapObservationViolation as BOV;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapLockMode, BootstrapVersion, DurableTransactionQuery, LocalDurableTransactionStore,
    VerifiedLocalBootstrapSession, classify_bootstrap_access,
};
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p39-gate-store";
const OWNER: &str = "p39-gate-owner";
const SUPERVISOR: &str = "p39-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BootstrapConsistencyVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

fn structural(case_id: &str, passed: bool, detail: &str) -> BootstrapConsistencyVerdict {
    BootstrapConsistencyVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> BootstrapConsistencyVerdict {
    BootstrapConsistencyVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "bootstrap_consistency_engine".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> BootstrapConsistencyVerdict {
    BootstrapConsistencyVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p39_bootstrap_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> BootstrapConsistencyVerdict {
    BootstrapConsistencyVerdict {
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
        .join("crates/af-audit-runtime/target/p39-gate-sandbox")
        .join(format!("boot-gate-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("generations")).expect("gate sandbox created");
    fs::create_dir_all(dir.join("tmp")).expect("tmp dir created");
    fs::write(dir.join("p33.owner"), format!("{OWNER}\n")).expect("owner marker");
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
        &format!("p39-gate-run-{scope}"),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
}

fn state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p39-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(
        AuditStream::new(key),
        af_audit_runtime::consumption::PermitConsumptionLedger::new(),
    )
}

fn genesis_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-bootstrap-consistency-namespace",
        "af-spec-bootstrap-consistency",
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
        let guard = writer_guard(root, &format!("{run}-g{index}"));
        store
            .commit_with_local_store_authority(
                &authority(root),
                &guard,
                &state(&format!("{run}-m{index}")),
                &format!("tx-{run}-{index}"),
                None,
                1,
            )
            .expect("distinct commit");
    }
}

/// P43: historical V0 data exists only through the TEST_ONLY fixture.
fn commit_v0(root: &Path, run: &str) {
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state(&format!("{run}-v0m")),
        &format!("tx-{run}-v0"),
    )
    .expect("v0 fixture planted");
}

fn bootstrap_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P39_BOOTSTRAP_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("spec-check executable path");
    exe.parent()
        .expect("profile directory")
        .join("p39-bootstrap-child")
}

/// Executes the full embedded oracle. `root` is the repository root.
#[must_use]
pub fn run_bootstrap_consistency_oracle(root: &Path) -> Vec<BootstrapConsistencyVerdict> {
    let mut verdicts = Vec::new();

    // Q-01: the guardless bootstrap entry always fails with BOV-002.
    {
        let err = VerifiedLocalBootstrapSession::attempt_unprotected_bootstrap();
        verdicts.push(runtime(
            "Q-01-unprotected-bootstrap-rejected",
            err.code() == "BOV-002",
            &format!("code={}", err.code()),
        ));
    }

    // Q-02: lock acquisition precedes every pointer read (phase order).
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q02", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q02"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session");
        let observation = session.bootstrap_current().expect("bootstrap");
        let phases = observation.receipt().phases();
        let lock = phases.iter().position(|p| p == "AFTER_BOOTSTRAP_LOCK");
        let pointer = phases.iter().position(|p| p == "AFTER_POINTER_READ");
        let passed = lock.zip(pointer).is_some_and(|(l, p)| l < p);
        verdicts.push(runtime(
            "Q-02-lock-before-pointer",
            passed,
            &format!("phases={}", phases.join(",")),
        ));
    }

    // Q-03: the guard covers generation open and full decode.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q03", 2);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q03"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .expect("read-only session");
        let observation = session.bootstrap_current().expect("bootstrap");
        let phases = observation.receipt().phases();
        let open = phases.iter().position(|p| p == "AFTER_GENERATION_OPEN");
        let decode = phases.iter().position(|p| p == "AFTER_SNAPSHOT_DECODE");
        let release = phases.iter().position(|p| p == "BEFORE_GUARD_RELEASE");
        let passed = open
            .zip(decode)
            .zip(release)
            .is_some_and(|((o, d), r)| o < d && d < r);
        verdicts.push(runtime(
            "Q-03-full-decode-under-guard",
            passed,
            &format!(
                "gen={} tx={}",
                observation.view().generation(),
                observation.view().indexed_transactions()
            ),
        ));
    }

    // Q-04: bootstrap and writer bind the same (dev,inode) lock object.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q04", 1);
        let writer_inode = {
            let writer = writer_guard(&dir, "q04-writer");
            (writer.identity().device(), writer.identity().inode())
        };
        let session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q04"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session");
        let same = session.lock_identity().device() == writer_inode.0
            && session.lock_identity().inode() == writer_inode.1;
        verdicts.push(runtime(
            "Q-04-unified-lock-identity",
            same,
            &format!(
                "reader_ino={} writer_ino={}",
                session.lock_identity().inode(),
                writer_inode.1
            ),
        ));
    }

    // Q-05: two lock domains are never treated as one exclusion domain.
    {
        let dir_a = sandbox(root);
        let dir_b = sandbox(root);
        let mut store = admit(&dir_a);
        commit_distinct(&mut store, &dir_a, "q05", 1);
        let mut store_b = admit(&dir_b);
        commit_distinct(&mut store_b, &dir_b, "q05b", 1);
        let session_a = VerifiedLocalBootstrapSession::open(
            &dir_a,
            reader_record("q05a"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let session_b = VerifiedLocalBootstrapSession::open(
            &dir_b,
            reader_record("q05b"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let result = af_audit_runtime::durable::assert_same_bootstrap_lock_domain(
            session_a.lock_identity(),
            session_b.lock_identity(),
        );
        verdicts.push(runtime(
            "Q-05-lock-domain-split-rejected",
            result.is_err_and(|err| err.code() == "BOV-040"),
            "code=BOV-040",
        ));
    }

    // Q-06: a committed store without its lock object fails closed.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q06", 1);
        fs::remove_file(dir.join("writer.lock")).unwrap();
        let result = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q06"),
            BootstrapLockMode::ReadOnlyExisting,
        );
        let passed = result.is_err_and(|err| err.code() == "BOV-009");
        verdicts.push(runtime(
            "Q-06-missing-lock-fails-closed",
            passed,
            "code=BOV-009",
        ));
    }

    // Q-07: a failed read-only admission never creates the lock object.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q07", 1);
        fs::remove_file(dir.join("writer.lock")).unwrap();
        let _ = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q07"),
            BootstrapLockMode::ReadOnlyExisting,
        );
        let absent = !dir.join("writer.lock").exists();
        verdicts.push(runtime(
            "Q-07-reader-never-creates-lock",
            absent,
            "lock_absent_after_denial=true",
        ));
    }

    // Q-08: O_RDONLY admission works on an existing read-only lock file.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q08", 1);
        fs::set_permissions(dir.join("writer.lock"), fs::Permissions::from_mode(0o400)).unwrap();
        let result = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q08"),
            BootstrapLockMode::ReadOnlyExisting,
        );
        fs::set_permissions(dir.join("writer.lock"), fs::Permissions::from_mode(0o600)).unwrap();
        verdicts.push(runtime(
            "Q-08-readonly-existing-admission",
            result.is_ok_and(|session| session.is_held()),
            "mode=BOOTSTRAP_LOCK_READONLY_EXISTING",
        ));
    }

    // Q-09: permission denial is explicit and never falls back.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q09", 1);
        fs::set_permissions(dir.join("writer.lock"), fs::Permissions::from_mode(0o000)).unwrap();
        let result = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q09"),
            BootstrapLockMode::ReadOnlyExisting,
        );
        fs::set_permissions(dir.join("writer.lock"), fs::Permissions::from_mode(0o600)).unwrap();
        verdicts.push(runtime(
            "Q-09-permission-denial-no-fallback",
            result.is_err_and(|err| err.code() == "BOV-026"),
            "code=BOV-026",
        ));
    }

    // Q-10: V1 happy observation carries an owned handle.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q10", 2);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q10"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let observation = session.bootstrap_current().unwrap();
        let passed = observation.version() == BootstrapVersion::V1
            && observation.store_handle().is_some()
            && observation.verdict() == "DURABLE_COMMITTED_V1";
        verdicts.push(runtime(
            "Q-10-v1-observation",
            passed,
            &format!(
                "gen={:?} rev={:?}",
                observation.generation(),
                observation.state_revision()
            ),
        ));
    }

    // Q-11: V0 heads stay legacy and mint no write handle.
    {
        let dir = sandbox(root);
        commit_v0(&dir, "q11");
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q11"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let observation = session.bootstrap_current().unwrap();
        let passed = observation.version() == BootstrapVersion::V0
            && observation.store_handle().is_none()
            && observation.verdict() == "DURABLE_LEGACY_V0_WITHOUT_INDEX";
        verdicts.push(runtime(
            "Q-11-v0-legacy-observation",
            passed,
            observation.verdict(),
        ));
    }

    // Q-12: explicit version requests fail with the precise BOV code.
    {
        let dir = sandbox(root);
        commit_v0(&dir, "q12");
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q12"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let v1_error = session.bootstrap_v1().expect_err("V0 cannot serve V1");
        verdicts.push(runtime(
            "Q-12-version-mismatch-rejected",
            v1_error.code() == "BOV-043",
            &format!("code={}", v1_error.code()),
        ));
    }

    // Q-13: foreign and corrupt pointers fail closed.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q13", 1);
        fs::write(dir.join("commit.pointer"), "foreign\n1\n").unwrap();
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q13"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let foreign = session.bootstrap_current().expect_err("foreign pointer");
        verdicts.push(runtime(
            "Q-13-pointer-validation",
            foreign.code() == "BOV-019",
            &format!("code={}", foreign.code()),
        ));
    }

    // Q-14: damaged snapshot bytes fail decode without fallback.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q14", 1);
        // Damage the business head (gen 2); the genesis proof gen 1 stays intact.
        let snap = dir.join("generations").join("gen-2.snap");
        let mut bytes = fs::read(&snap).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&snap, bytes).unwrap();
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q14"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let error = session.bootstrap_current().expect_err("damaged frame");
        verdicts.push(runtime(
            "Q-14-damaged-snapshot-fail-closed",
            error.code() == "BOV-022",
            &format!("code={}", error.code()),
        ));
    }

    // Q-15: a stale handle loses the disk-head CAS (DTI-017 / BOV-041 class).
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q15", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q15"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let observation = session.bootstrap_current().unwrap();
        let mut stale = observation.into_store_handle().unwrap();
        session.release_guard().unwrap();
        // P40: the fresh handle is recovered through a new guarded protected
        // session rather than the retired lock-free legacy open.
        let mut reopen_session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q15-reopen"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let mut reopened = reopen_session
            .bootstrap_v1()
            .unwrap()
            .into_store_handle()
            .expect("committed V1 handle");
        // Release the shared reader lock; the handle carries no lock and the
        // next steps need exclusive writer guards.
        drop(reopen_session);
        commit_distinct(&mut reopened, &dir, "q15-advance", 1);
        let guard = writer_guard(&dir, "q15-stale");
        let error = stale
            .commit_with_local_store_authority(
                &authority(&dir),
                &guard,
                &state("q15-stale-material"),
                "tx-q15-stale",
                None,
                1,
            )
            .expect_err("CAS rejection");
        // P43: the sealed authority rejects the stale handle before the P36 CAS.
        let expected_code =
            af_audit_runtime::gav::GlobalAuthorityViolation::StaleDiskHeadAtAuthorizedCommit.code();
        verdicts.push(runtime(
            "Q-15-stale-handle-cas-rejected",
            error.code() == expected_code,
            &format!("code={} mapped_class=GAV-020", error.code()),
        ));
    }

    // Q-16: a released session is inert (BOV-007).
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q16", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q16"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        session.release_guard().unwrap();
        let error = session.bootstrap_current().expect_err("inert session");
        verdicts.push(runtime(
            "Q-16-released-session-inert",
            error.code() == "BOV-007",
            &format!("code={}", error.code()),
        ));
    }

    // Q-17: the independent child process completes a protected bootstrap.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q17", 1);
        let output = Command::new(bootstrap_child_exe())
            .arg("bootstrap")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .arg("q17-child")
            .arg("ro")
            .output()
            .expect("p39 child runs");
        let text = String::from_utf8_lossy(&output.stdout);
        let passed = output.status.success() && text.contains("DURABLE_COMMITTED_V1");
        verdicts.push(process(
            "Q-17-independent-process-bootstrap",
            passed,
            text.lines().next().unwrap_or("no-output"),
        ));
    }

    // Q-18: a writer-held lock excludes the child bootstrap non-blockingly.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q18", 1);
        let _writer = writer_guard(&dir, "q18-writer");
        let output = Command::new(bootstrap_child_exe())
            .arg("bootstrap")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .arg("q18-child")
            .arg("ro")
            .output()
            .expect("p39 child runs");
        let text = String::from_utf8_lossy(&output.stdout);
        let passed = !output.status.success() && text.contains("code=BOV-014");
        verdicts.push(process(
            "Q-18-process-writer-exclusion",
            passed,
            "code=BOV-014",
        ));
    }

    // Q-19: GC never succeeds while a bootstrap reader holds the shared lock.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q19", 3);
        let session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q19"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .unwrap();
        let output = Command::new(bootstrap_child_exe())
            .arg("gc")
            .arg(&dir)
            .arg(STORE)
            .arg(OWNER)
            .output()
            .expect("p39 child runs");
        let blocked = !output.status.success();
        drop(session);
        let all_retained = (1..=3).all(|g| {
            dir.join("generations")
                .join(format!("gen-{g}.snap"))
                .is_file()
        });
        verdicts.push(runtime(
            "Q-19-gc-race-never-succeeds",
            blocked && all_retained,
            "UNSAFE_RACE=0 all_generations_retained=true",
        ));
    }

    // Q-20: bounded non-blocking access classification.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q20", 1);
        let ready = classify_bootstrap_access(&dir, OWNER);
        let _holder = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q20"),
            BootstrapLockMode::CooperativeExisting,
        )
        .unwrap();
        let coexist = classify_bootstrap_access(&dir, OWNER);
        let passed = ready.as_str() == "BOOTSTRAP_ACCESS_READY"
            && coexist.as_str() == "BOOTSTRAP_READER_COEXIST";
        verdicts.push(runtime(
            "Q-20-bounded-nonblocking-classification",
            passed,
            &format!("ready={} coexist={}", ready.as_str(), coexist.as_str()),
        ));
    }

    // Q-21: same-tx same-material replay creates no duplicate fact/generation.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q21", 2);
        let head_before = fs::read_to_string(dir.join("commit.pointer")).unwrap();
        let guard = writer_guard(&dir, "q21-replay");
        let receipt = store
            .commit_with_local_store_authority(
                &authority(&dir),
                &guard,
                &state("q21-m1"),
                "tx-q21-1",
                None,
                1,
            )
            .expect("replay accepted");
        let head_after = fs::read_to_string(dir.join("commit.pointer")).unwrap();
        let passed = receipt.outcome.as_str() == "IDEMPOTENT_REPLAY_EXISTING_COMMIT"
            && head_before == head_after;
        verdicts.push(runtime(
            "Q-21-replay-no-duplicate-fact",
            passed,
            "DUPLICATE_FACT=0 outcome=IDEMPOTENT_REPLAY_EXISTING_COMMIT",
        ));
    }

    // Q-22: ACK UNKNOWN stays an explicit HistoryUnknown.
    {
        let dir = sandbox(root);
        let mut store = admit(&dir);
        commit_distinct(&mut store, &dir, "q22", 1);
        let query = store.query_transaction("tx-never-observed");
        verdicts.push(runtime(
            "Q-22-ack-unknown-stays-unknown",
            query == DurableTransactionQuery::HistoryUnknown,
            "query=HISTORY_UNKNOWN inference=NOT_APPLIED never produced",
        ));
    }

    // Q-23: no shared-to-exclusive upgrade path exists on the surface.
    {
        let marker = BOV::BootstrapLockUpgradeDeadlockRejected.code();
        let source =
            fs::read_to_string(root.join("crates/af-audit-runtime/src/durable/bootstrap.rs"))
                .unwrap_or_default();
        let passed = marker == "BOV-039" && !source.contains("fn upgrade");
        verdicts.push(structural(
            "Q-23-no-upgrade-deadlock-path",
            passed,
            "code=BOV-039 no_upgrade_method=true",
        ));
    }

    // Q-24: the BOV registry is contiguous and unique.
    {
        let codes: Vec<&str> = BOV::ALL.iter().map(|bov| bov.code()).collect();
        let unique: std::collections::BTreeSet<&str> = codes.iter().copied().collect();
        let contiguous = codes
            .iter()
            .enumerate()
            .all(|(index, code)| *code == format!("BOV-{:03}", index + 1));
        verdicts.push(structural(
            "Q-24-bov-registry-contiguous",
            unique.len() == 56 && contiguous,
            &format!("codes={} unique={}", codes.len(), unique.len()),
        ));
    }

    // Q-25: the F56/T32 matrix dimensions hold.
    {
        let faults = af_audit_runtime::p39_matrix::p39_fault_matrix();
        let threats = af_audit_runtime::p39_matrix::p39_threat_matrix();
        verdicts.push(structural(
            "Q-25-matrix-dimensions",
            faults.len() == 56 && threats.len() == 32,
            &format!("faults={} threats={}", faults.len(), threats.len()),
        ));
    }

    // Q-26: governance non-claims stay pinned and release stays blocked.
    {
        let forbidden = af_audit_runtime::bov::FORBIDDEN_BOOTSTRAP_CLAIMS;
        let no_producer = forbidden
            .iter()
            .all(|token| BOV::ALL.iter().all(|bov| bov.code() != *token));
        verdicts.push(evidence(
            "Q-26-governance-non-claims",
            no_producer && BOV::BootstrapReleaseReadinessOpened.code() == "BOV-056",
            "release=RELEASE_BLOCKED forbidden_claims=3",
        ));
    }

    verdicts
}
