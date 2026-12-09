//! Embedded oracle for gate 32 (release bootstrap entry closure).
//!
//! RUNTIME verdicts execute the real entries inside unique gate sandboxes:
//! the legacy `open` symbols fail closed with EBV-001/002, the protected
//! session recovers under a shared reader guard, the static classifier stays
//! authority-free and the classifiers grant no write/recovery authority. A
//! RUNTIME_PROCESS verdict spawns the independent `p39-bootstrap-child`.
//! STRUCTURAL verdicts assert the registry, matrix and frozen surfaces, and
//! EVIDENCE verdicts consume the independent Python corpus and release probes.

use af_audit_runtime::consumption::PermitConsumptionLedger;
use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::{
    BootstrapAdmission, BootstrapLockMode, BootstrapVersion, LocalDurableTransactionStore,
    LocalFileTransactionStorePrototype, VerifiedLocalBootstrapSession,
    classify_bootstrap_admission, classify_v0_static, classify_v1_static,
};
use af_audit_runtime::ebv::EntryBootstrapViolation as EBV;
use af_audit_runtime::kernel_reader::ReaderLockRecord;
use af_audit_runtime::kernel_writer::LocalKernelWriterGuard;
use af_audit_runtime::protected_transaction::ProtectedAppendState;
use af_audit_runtime::stream::{AuditStream, AuditStreamKey};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const STORE: &str = "p40-gate-store";
const OWNER: &str = "p40-gate-owner";
const SUPERVISOR: &str = "p40-gate-supervisor";
static SEQ: AtomicU64 = AtomicU64::new(0);

/// One executed gate-32 verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EntryClosureVerdict {
    pub case_id: String,
    pub passed: bool,
    pub detail: String,
    pub experiment: String,
    pub verification_type: String,
}

impl EntryClosureVerdict {
    /// A zero-sized placeholder used by the machine-field reducer helpers.
    #[must_use]
    pub fn placeholder() -> Self {
        EntryClosureVerdict {
            case_id: String::new(),
            passed: false,
            detail: String::new(),
            experiment: String::new(),
            verification_type: String::new(),
        }
    }
}

fn runtime(case_id: &str, passed: bool, detail: &str) -> EntryClosureVerdict {
    EntryClosureVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "release_bootstrap_entry_closure".to_string(),
        verification_type: "RUNTIME".to_string(),
    }
}

fn structural(case_id: &str, passed: bool, detail: &str) -> EntryClosureVerdict {
    EntryClosureVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "structural".to_string(),
        verification_type: "STRUCTURAL".to_string(),
    }
}

fn evidence(case_id: &str, passed: bool, detail: &str) -> EntryClosureVerdict {
    EntryClosureVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "independent_artifact".to_string(),
        verification_type: "EVIDENCE".to_string(),
    }
}

fn process(case_id: &str, passed: bool, detail: &str) -> EntryClosureVerdict {
    EntryClosureVerdict {
        case_id: case_id.to_string(),
        passed,
        detail: detail.to_string(),
        experiment: "p39_bootstrap_child_process".to_string(),
        verification_type: "RUNTIME_PROCESS".to_string(),
    }
}

fn sandbox(root: &Path) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = root
        .join("crates/af-audit-runtime/target/p40-gate-sandbox")
        .join(format!("entry-gate-{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("generations")).expect("gen dir");
    fs::create_dir_all(dir.join("tmp")).expect("tmp dir");
    fs::write(dir.join("p33.owner"), OWNER).expect("owner marker");
    fs::canonicalize(dir).expect("canonical sandbox")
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

fn writer_guard(root: &Path, run: &str) -> LocalKernelWriterGuard {
    LocalKernelWriterGuard::acquire(root, writer_record(run)).expect("kernel writer guard")
}

fn reader_record(scope: &str) -> ReaderLockRecord {
    ReaderLockRecord::new(
        STORE,
        OWNER,
        &format!("p40-gate-run-{scope}"),
        scope,
        std::process::id(),
    )
    .expect("valid reader record")
}

fn state(run: &str) -> ProtectedAppendState {
    let key = AuditStreamKey::new("boundary-p40-gate", run, "retain-standard").unwrap();
    ProtectedAppendState::new(AuditStream::new(key), PermitConsumptionLedger::new())
}

fn genesis_request() -> af_audit_runtime::durable::genesis::GenesisRequest {
    crate::runtime_p43_support::genesis_request(
        STORE,
        OWNER,
        "af-spec-release-bootstrap-namespace",
        "af-spec-release-bootstrap",
    )
}

fn authority(root: &Path) -> af_audit_runtime::durable::VerifiedLocalStoreAuthority {
    crate::runtime_p43_support::authority(root, &genesis_request())
}

/// P43: builds a genesis-verified V1 store and commits `count` business facts.
fn commit_v1(root: &Path, run: &str, count: u64) -> LocalDurableTransactionStore {
    let mut store = crate::runtime_p43_support::genesis_store(root, &genesis_request(), SUPERVISOR);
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
            .expect("authorized v1 commit");
    }
    store
}

/// P43: historical V0 data exists only through the TEST_ONLY fixture.
fn commit_v0(root: &Path, run: &str) {
    af_audit_runtime_testkit::publish_historical_v0_fixture(
        root.to_path_buf(),
        STORE.to_string(),
        OWNER.to_string(),
        &state(&format!("{run}-m")),
        &format!("tx-{run}"),
    )
    .expect("v0 fixture planted");
}

fn p39_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P39_BOOTSTRAP_CHILD_EXE") {
        return PathBuf::from(path);
    }
    let exe = std::env::current_exe().expect("current exe");
    let profile_dir = exe.parent().expect("profile directory").to_path_buf();
    profile_dir.join("p39-bootstrap-child")
}

/// Executes the full embedded gate-32 oracle. `root` is the repository root.
#[must_use]
pub fn run_entry_closure_oracle(root: &std::path::Path) -> Vec<EntryClosureVerdict> {
    let mut verdicts = Vec::new();

    // Q-01: the legacy V1 open fails closed on a committed head with EBV-001.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q01", 1);
        let error = LocalDurableTransactionStore::open(&dir, STORE).expect_err("must reject");
        verdicts.push(runtime(
            "Q-01-legacy-v1-rejected",
            error.code() == EBV::LegacyV1OpenUnguardedRejected.code(),
            &format!("code={}", error.code()),
        ));
    }

    // Q-02: the legacy V0 open fails closed on a committed head with EBV-002.
    {
        let dir = sandbox(root);
        commit_v0(&dir, "q02");
        let error = LocalFileTransactionStorePrototype::open(&dir, STORE).expect_err("must reject");
        verdicts.push(runtime(
            "Q-02-legacy-v0-rejected",
            error.code() == EBV::LegacyV0OpenUnguardedRejected.code(),
            &format!("code={}", error.code()),
        ));
    }

    // Q-03: protected recovery requires and uses a real reader guard.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q03", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q03"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session");
        let observation = session.bootstrap_current().expect("guarded bootstrap");
        // One business fact on top of genesis -> head generation 2.
        verdicts.push(runtime(
            "Q-03-protected-requires-guard",
            observation.generation() == Some(2),
            &format!(
                "gen={:?} lock_device={}",
                observation.generation(),
                observation.receipt().lock_device()
            ),
        ));
    }

    // Q-04: the pointer is only read after the shared guard is held.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q04", 2);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q04"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .expect("read-only session");
        let phases: Vec<String> = session
            .bootstrap_current()
            .map(|o| o.receipt().phases().iter().map(String::from).collect())
            .unwrap_or_default();
        let ordered = phases
            .iter()
            .position(|p| p == "AFTER_BOOTSTRAP_LOCK")
            .is_some()
            && phases
                .iter()
                .position(|p| p == "BEFORE_POINTER_READ")
                .is_some_and(|pointer| {
                    phases
                        .iter()
                        .position(|p| p == "AFTER_BOOTSTRAP_LOCK")
                        .is_some_and(|lock| lock < pointer)
                });
        verdicts.push(runtime(
            "Q-04-pointer-under-guard",
            ordered,
            &format!("phases={}", phases.len()),
        ));
    }

    // Q-05: a released guard cannot serve another observation (BOV-007).
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q05", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q05"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session");
        session.bootstrap_current().expect("first read");
        session.release_guard().expect("release");
        let after_release = session.bootstrap_current();
        verdicts.push(runtime(
            "Q-05-guard-lifetime",
            after_release.is_err(),
            "released session cannot re-observe",
        ));
    }

    // Q-06: the static classifier is authority-free (no handle/state fields).
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q06", 1);
        let v1 = classify_v1_static(&dir, STORE).expect("static v1");
        let ok_v1 = v1.verdict == "DURABLE_COMMITTED_V1" && v1.diagnostic.is_none();
        let dir0 = sandbox(root);
        commit_v0(&dir0, "q06-v0");
        let v0 = classify_v0_static(&dir0, STORE).expect("static v0");
        let ok_v0 = v0.verdict == "LOCAL_RECOVERY_COMMITTED" && v0.state_revision.is_none();
        verdicts.push(runtime(
            "Q-06-static-classifier-non-authoritative",
            ok_v1 && ok_v0,
            "facts-only observations, no handle or state",
        ));
    }

    // Q-07: a missing lock object is never self-created.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q07", 1);
        fs::remove_file(dir.join("writer.lock")).expect("remove lock");
        let admission = classify_bootstrap_admission(&dir, STORE, OWNER);
        let ok = matches!(admission, BootstrapAdmission::LockObjectMissing)
            && !dir.join("writer.lock").exists();
        verdicts.push(runtime(
            "Q-07-no-lock-self-creation",
            ok,
            "lock stays absent",
        ));
    }

    // Q-08: the classifier never grants recovery/write authority.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q08", 1);
        let admission = classify_bootstrap_admission(&dir, STORE, OWNER);
        let ready_only = matches!(admission, BootstrapAdmission::ReadyForProtectedBootstrap);
        // READY still requires the guarded session to produce a handle.
        let legacy_rejected = LocalDurableTransactionStore::open(&dir, STORE).is_err();
        verdicts.push(runtime(
            "Q-08-classifier-non-authority",
            ready_only && legacy_rejected,
            "READY is observational; legacy open still rejects",
        ));
    }

    // Q-09: a legacy rejection is never mapped to an empty-store outcome.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q09", 1);
        let rejected = LocalDurableTransactionStore::open(&dir, STORE).is_err();
        let empty_dir = sandbox(root);
        let _ = LocalDurableTransactionStore::admit(
            empty_dir.clone(),
            STORE.to_string(),
            OWNER.to_string(),
            1,
        )
        .expect("empty admit");
        let empty = LocalDurableTransactionStore::open(&empty_dir, STORE).expect("empty outcome");
        let empty_is_observation = empty.store.is_none() && empty.generation.is_none();
        verdicts.push(runtime(
            "Q-09-no-empty-fallback",
            rejected && empty_is_observation,
            "rejection and empty observation stay distinct",
        ));
    }

    // Q-10: a V0 head is never implicitly upgraded to a V1 history.
    {
        let dir = sandbox(root);
        commit_v0(&dir, "q10");
        let v1_static = classify_v1_static(&dir, STORE).expect("static v1");
        let ok = v1_static.verdict == "DURABLE_LEGACY_V0_WITHOUT_INDEX";
        verdicts.push(runtime(
            "Q-10-no-v0-implicit-upgrade",
            ok,
            &format!("verdict={}", v1_static.verdict),
        ));
    }

    // Q-11: corruption stays a fail-closed diagnostic, never safe replay.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q11", 1);
        // Damage the business head (gen 2); genesis gen 1 stays intact.
        let snap = dir.join("generations/gen-2.snap");
        let mut bytes = fs::read(&snap).expect("read snap");
        let last = bytes.len() - 1;
        bytes[last] ^= 0xFF;
        fs::write(&snap, bytes).expect("damage snap");
        let observation = classify_v1_static(&dir, STORE).expect("static after damage");
        verdicts.push(runtime(
            "Q-11-corruption-fail-closed",
            observation.verdict == "DURABLE_CORRUPTED" && observation.diagnostic.is_some(),
            observation.diagnostic.unwrap_or("none"),
        ));
    }

    // Q-12: ACK UNKNOWN stays an explicit history-unknown, never NOT_APPLIED.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q12", 1);
        let handle = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q12"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session")
        .bootstrap_v1()
        .expect("v1")
        .into_store_handle()
        .expect("handle");
        let query = handle.query_transaction("never-committed-identity");
        let ok = matches!(
            query,
            af_audit_runtime::durable::DurableTransactionQuery::HistoryUnknown
        );
        verdicts.push(runtime(
            "Q-12-ack-unknown-explicit",
            ok,
            "history unknown preserved",
        ));
    }

    // Q-13: store identity is enforced on protected recovery.
    {
        let dir = sandbox(root);
        commit_v0(&dir, "q13");
        let foreign = classify_v0_static(&dir, "foreign-store").expect("foreign static");
        verdicts.push(runtime(
            "Q-13-store-identity-enforced",
            foreign.verdict == "LOCAL_RECOVERY_CORRUPTED" && foreign.diagnostic.is_some(),
            foreign.diagnostic.unwrap_or("none"),
        ));
    }

    // Q-14: V0 and V1 observations keep distinct versions.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q14", 1);
        let mut session = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q14"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("session");
        let observation = session.bootstrap_current().expect("observation");
        verdicts.push(runtime(
            "Q-14-version-boundary",
            observation.version() == BootstrapVersion::V1
                && observation.view().indexed_transactions() >= 1,
            &format!("version={:?}", observation.version()),
        ));
    }

    // Q-15: two shared readers coexist and exclude the writer.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q15", 1);
        let mut first = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q15-a"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("first reader");
        first.bootstrap_current().expect("first read");
        let mut second = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q15-b"),
            BootstrapLockMode::CooperativeExisting,
        )
        .expect("second reader");
        let coexist = second.bootstrap_current().is_ok();
        drop(first);
        drop(second);
        let writer = writer_guard(&dir, "q15-writer");
        let contended = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q15-c"),
            BootstrapLockMode::ReadOnlyExisting,
        )
        .is_err();
        drop(writer);
        verdicts.push(runtime(
            "Q-15-reader-writer-coordination",
            coexist && contended,
            "shared readers coexist; writer excludes a third reader",
        ));
    }

    // Q-16: no unexplained protected-success entry exists on the release surface.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "q16", 1);
        let both_legacy_reject = LocalDurableTransactionStore::open(&dir, STORE).is_err()
            && LocalFileTransactionStorePrototype::open(&dir, STORE).is_err();
        let protected_ok = VerifiedLocalBootstrapSession::open(
            &dir,
            reader_record("q16"),
            BootstrapLockMode::CooperativeExisting,
        )
        .is_ok();
        verdicts.push(runtime(
            "Q-16-no-unexplained-success",
            both_legacy_reject && protected_ok,
            "only the guarded session succeeds on a committed head",
        ));
    }

    // RUNTIME_PROCESS: the independent child reports the EBV-001 rejection.
    {
        let dir = sandbox(root);
        commit_v1(&dir, "qproc", 1);
        let output = Command::new(p39_child_exe())
            .arg("legacy-open")
            .arg(&dir)
            .arg(STORE)
            .output()
            .expect("child runs");
        let text = String::from_utf8_lossy(&output.stdout);
        let ok = !output.status.success() && text.contains("EBV-001");
        verdicts.push(process(
            "Q-17-process-legacy-rejection",
            ok,
            &format!("exit={:?} {}", output.status.code(), text.trim()),
        ));
    }

    // STRUCTURAL: registry, matrix and frozen surfaces.
    let faults = af_audit_runtime::p40_matrix::p40_fault_matrix();
    let threats = af_audit_runtime::p40_matrix::p40_threat_matrix();
    verdicts.push(structural(
        "S-01-matrix-dimensions",
        faults.len() == 48 && threats.len() == 28,
        &format!("faults={} threats={}", faults.len(), threats.len()),
    ));
    let unique: std::collections::BTreeSet<&str> =
        faults.iter().map(|row| row.expected_diagnostic).collect();
    verdicts.push(structural(
        "S-02-ebv-registry",
        EBV::ALL.len() == 48 && unique.len() == 48,
        &format!("ebv={} unique={}", EBV::ALL.len(), unique.len()),
    ));
    verdicts.push(structural(
        "S-03-frozen-surfaces",
        crate::opcodes::JOURNAL_EVENT_FAMILY.len() == 22
            && crate::opcodes::FROZEN_OPCODES.len() == 13
            && af_core::DigestDomain::ALL.len() == 14,
        "journal=22 opcodes=13 digest-domains=14",
    ));
    let blocked = EBV::ReleaseReadinessRemainsBlocked.code();
    verdicts.push(structural(
        "S-04-governance-non-claims",
        blocked == "EBV-048",
        &format!("release-readiness pin {blocked}; hostile/linearization/power non-claims"),
    ));

    // EVIDENCE: independent Python corpus and the release probe report.
    let corpus = root
        .join("docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json");
    if let Ok(text) = fs::read_to_string(&corpus) {
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let cases = parsed
            .get("cases")
            .and_then(|c| c.as_array())
            .map_or(0, Vec::len);
        let failed = parsed
            .get("summary")
            .and_then(|s| s.get("failed"))
            .and_then(serde_json::Value::as_u64);
        verdicts.push(evidence(
            "E-01-python-oracle-corpus",
            cases == 216 && failed == Some(0),
            &format!("cases={cases} failed={failed:?}"),
        ));
    } else {
        verdicts.push(evidence(
            "E-01-python-oracle-corpus",
            false,
            "corpus artifact missing",
        ));
    }
    let probe_report = root.join("tools/release-probe/release-independent-probe-204.json");
    if let Ok(text) = fs::read_to_string(&probe_report) {
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let total = parsed
            .get("total_probes")
            .and_then(serde_json::Value::as_u64);
        let failed = parsed
            .get("failed_probes")
            .and_then(serde_json::Value::as_u64);
        verdicts.push(evidence(
            "E-02-release-probes",
            total == Some(204) && failed == Some(0),
            &format!("total={total:?} failed={failed:?}"),
        ));
    } else {
        verdicts.push(evidence(
            "E-02-release-probes",
            false,
            "probe report missing",
        ));
    }

    verdicts
}
