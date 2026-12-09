//! Embedded gate-33 oracle. Each verdict executes a real sandbox genesis
//! operation (RUNTIME), an independent `p41-genesis-child` process
//! (RUNTIME_PROCESS), a source/registry assertion (STRUCTURAL) or an evidence
//! artifact check (EVIDENCE). No verdict is a hardcoded boolean.

use af_audit_runtime::durable::crash::identity::CrashChildRole;
use af_audit_runtime::durable::crash::writer::{LocalWriterEpoch, WriterLockRecord};
use af_audit_runtime::durable::genesis::{
    GenesisFaultPoint, GenesisLockGuard, GenesisRequest, StoreProvenance, admit_fresh_genesis,
    classify_genesis_state, classify_store_provenance, detect_binding_conflict,
    forbidden_inference_codes, initialize_store_genesis, replay_genesis,
};
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const BASE: &str = "target/p41-gate-genesis";
const STORE: &str = "p41-gate-store";
const OWNER: &str = "p41-gate-owner";
const SUPERVISOR: &str = "p41-gate-supervisor";
const LOCK_NAME: &str = "writer.lock";
const POINTER: &str = "commit.pointer";
const GEN_DIR: &str = "generations";
const TMP_DIR: &str = "tmp";
const OWNER_MARKER: &str = "p33.owner";

static SEQ: AtomicU64 = AtomicU64::new(0);

/// One embedded oracle verdict.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StoreGenesisVerdict {
    pub case_id: String,
    pub passed: bool,
    pub verification_type: String,
    pub detail: String,
}

impl StoreGenesisVerdict {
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
        store_namespace: format!("p41-gate-namespace-{run}"),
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

fn admitted_sandbox(run: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), OWNER).expect("owner marker");
    fs::canonicalize(root).expect("canonical sandbox")
}

/// Sandbox owner identity matching the independent child binary's fixed
/// `p41-owner` constant, so process verdicts exercise the same labels the
/// child uses internally.
const CHILD_OWNER: &str = "p41-owner";

fn child_sandbox(run: &str) -> PathBuf {
    let root = Path::new(BASE).join(format!("{run}-{}", SEQ.fetch_add(1, Ordering::Relaxed)));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(GEN_DIR)).expect("gen dir");
    fs::create_dir_all(root.join(TMP_DIR)).expect("tmp dir");
    fs::write(root.join(OWNER_MARKER), CHILD_OWNER).expect("child owner marker");
    fs::canonicalize(root).expect("canonical sandbox")
}

fn p41_child_exe() -> PathBuf {
    if let Ok(path) = std::env::var("AF_P41_GENESIS_CHILD_EXE") {
        return PathBuf::from(path);
    }
    // The gate binary and the child both live in the same target profile dir.
    let exe = std::env::current_exe().expect("current exe");
    let profile_dir = exe.parent().expect("profile directory").to_path_buf();
    profile_dir.join("p41-genesis-child")
}

fn run_child(args: &[&str]) -> (bool, String) {
    let output = Command::new(p41_child_exe())
        .args(args)
        .output()
        .expect("p41 genesis child runs");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    )
}

/// Executes the full embedded oracle suite inside gate-owned sandboxes.
#[must_use]
pub fn run_store_genesis_oracle(root: &Path) -> Vec<StoreGenesisVerdict> {
    let mut verdicts = Vec::new();

    // ---- A: observation vs authority ----
    {
        let sandbox = admitted_sandbox("a-empty");
        let observed = af_audit_runtime::durable::genesis::inspect_materials(&sandbox, OWNER)
            .expect("inspect");
        let no_authority = !observed.hint().grants_genesis_authority();
        verdicts.push(StoreGenesisVerdict::runtime(
            "A-01-empty-hint-not-authority",
            no_authority,
            observed.hint().as_str(),
        ));
    }
    {
        let sandbox = admitted_sandbox("a-unknown");
        fs::write(sandbox.join("mystery.dat"), b"x").expect("unknown file");
        let err = admit_fresh_genesis(&sandbox, &request("a-unknown"), writer_record("a-unknown"))
            .expect_err("unknown material blocks");
        verdicts.push(StoreGenesisVerdict::runtime(
            "A-02-unknown-material-blocks",
            err.code() == GNV::UnknownDurableMaterialPresent.code(),
            err.code(),
        ));
    }

    // ---- C: lock / owner identity ----
    {
        let sandbox = admitted_sandbox("c-oexcl");
        let guard = GenesisLockGuard::establish(&sandbox, writer_record("c-oexcl"))
            .expect("first creation");
        let created = guard.establishment().as_str() == "GENESIS_LOCK_CREATED";
        verdicts.push(StoreGenesisVerdict::runtime(
            "C-01-oexcl-first-creation",
            created && sandbox.join(LOCK_NAME).exists(),
            guard.establishment().as_str(),
        ));
        let second = GenesisLockGuard::establish(&sandbox, writer_record("c-oexcl-b"));
        let second_detail = second.as_ref().map_or_else(
            |e| e.code().to_string(),
            |_| "UNEXPECTED-SUCCESS".to_string(),
        );
        verdicts.push(StoreGenesisVerdict::runtime(
            "C-02-second-initializer-excluded",
            second.is_err_and(|e| e.code() == GNV::ConcurrentInitializerExcluded.code()),
            second_detail,
        ));
    }
    {
        let sandbox = admitted_sandbox("c-owner");
        let admission =
            admit_fresh_genesis(&sandbox, &request("c-owner"), writer_record("c-owner"))
                .expect("admission");
        let receipt = admission.publish(None).expect("publication");
        // The owner marker is bound inside the locked publication.
        let marker_ok = fs::read_to_string(sandbox.join(OWNER_MARKER)).is_ok_and(|v| v == OWNER);
        verdicts.push(StoreGenesisVerdict::runtime(
            "C-04-owner-binding-under-lock",
            marker_ok && receipt.lock_inode() != 0,
            receipt.ack_stage(),
        ));
    }

    // ---- D: coherent atomic publication ----
    {
        let sandbox = admitted_sandbox("d-coherent");
        let admission = admit_fresh_genesis(
            &sandbox,
            &request("d-coherent"),
            writer_record("d-coherent"),
        )
        .expect("admission");
        let receipt = admission.publish(None).expect("publication");
        let coherent = receipt.generation() == 1
            && receipt.state_revision() == 1
            && sandbox.join(POINTER).exists()
            && sandbox.join(GEN_DIR).join("gen-1.snap").exists()
            && sandbox.join(LOCK_NAME).exists()
            && receipt.ack_stage() == "GENESIS_ACK_RETURNED";
        verdicts.push(StoreGenesisVerdict::runtime(
            "D-01-coherent-genesis",
            coherent,
            receipt.ack_stage(),
        ));
    }

    // ---- E: recovery / ACK ----
    {
        let sandbox = admitted_sandbox("e-partial");
        fs::write(
            sandbox.join(LOCK_NAME),
            b"child_role=writer\nstore_identity=p41-gate-store\n",
        )
        .expect("orphan lock");
        let err = admit_fresh_genesis(&sandbox, &request("e-partial"), writer_record("e-partial"))
            .expect_err("partial not fresh");
        verdicts.push(StoreGenesisVerdict::runtime(
            "E-01-partial-not-fresh",
            err.code() == GNV::PartialGenesisNotFresh.code(),
            err.code(),
        ));
    }
    {
        let sandbox = admitted_sandbox("e-nopointer");
        fs::write(sandbox.join(LOCK_NAME), b"child_role=writer\n").expect("lock only");
        let state = classify_genesis_state(&sandbox, OWNER).expect("state");
        verdicts.push(StoreGenesisVerdict::runtime(
            "E-02-no-pointer-not-never-initialized",
            !state.permits_fresh_genesis(),
            state.phase.as_str(),
        ));
    }
    {
        let sandbox = admitted_sandbox("e-ackunknown");
        let outcome = initialize_store_genesis(
            &sandbox,
            &request("e-ackunknown"),
            writer_record("e-ackunknown"),
            Some(GenesisFaultPoint::AfterSyncBeforeGenesisAck),
        );
        let ack_withheld = outcome
            .result
            .as_ref()
            .is_err_and(|e| e.code() == GNV::GenesisAckBeforeSyncRejected.code());
        let replay = replay_genesis(&sandbox, &request("e-ackunknown")).is_ok();
        verdicts.push(StoreGenesisVerdict::runtime(
            "E-04-ack-unknown-recoverable",
            ack_withheld && sandbox.join(POINTER).exists() && replay,
            "ACK-withheld-but-durable",
        ));
    }
    {
        let sandbox = admitted_sandbox("e-acksync");
        let admission =
            admit_fresh_genesis(&sandbox, &request("e-acksync"), writer_record("e-acksync"))
                .expect("admission");
        let receipt = admission.publish(None).expect("publication");
        verdicts.push(StoreGenesisVerdict::runtime(
            "E-05-ack-after-sync",
            receipt.ack_stage() == "GENESIS_ACK_RETURNED",
            receipt.ack_stage(),
        ));
    }

    // ---- F: replay / conflict ----
    {
        let sandbox = admitted_sandbox("f-replay");
        let first = admit_fresh_genesis(&sandbox, &request("f-replay"), writer_record("f-replay"))
            .expect("admission")
            .publish(None)
            .expect("first");
        let outcome = replay_genesis(&sandbox, &request("f-replay")).expect("replay");
        let replayed = outcome.receipt.expect("receipt");
        verdicts.push(StoreGenesisVerdict::runtime(
            "F-02-idempotent-replay",
            replayed.genesis_identity() == first.genesis_identity() && replayed.generation() == 1,
            outcome.verdict,
        ));
    }
    {
        let original = request("f-material");
        let conflicting = GenesisRequest {
            canonical_material: "f-material|different".to_string(),
            ..original.clone()
        };
        let conflict = detect_binding_conflict(&original, &conflicting)
            .expect_err("same slot different material");
        verdicts.push(StoreGenesisVerdict::runtime(
            "F-03-same-slot-diff-material-conflict",
            conflict.code() == GNV::SameGenesisDifferentMaterialConflict.code(),
            conflict.code(),
        ));
    }
    {
        let sandbox = admitted_sandbox("f-corrupt");
        admit_fresh_genesis(&sandbox, &request("f-corrupt"), writer_record("f-corrupt"))
            .expect("admission")
            .publish(None)
            .expect("genesis");
        let mut prefixed = vec![0, 0, 0, 8];
        prefixed.extend_from_slice(b"AFP36LS1truncated");
        fs::write(sandbox.join(GEN_DIR).join("gen-1.snap"), prefixed).expect("corrupt gen");
        let err = replay_genesis(&sandbox, &request("f-corrupt")).expect_err("corrupt fails");
        verdicts.push(StoreGenesisVerdict::runtime(
            "F-04-corrupt-generation-fails-closed",
            err.code() == GNV::GenesisHistoryUnknownRecoveryRequired.code(),
            err.code(),
        ));
    }

    // ---- G: concurrent initialization ----
    {
        let sandbox = admitted_sandbox("g-concurrent");
        let first = admit_fresh_genesis(&sandbox, &request("g-concurrent"), writer_record("g-a"))
            .expect("first admitted");
        let second = admit_fresh_genesis(&sandbox, &request("g-concurrent"), writer_record("g-b"));
        let excluded = second.is_err();
        first.publish(None).expect("first publishes");
        verdicts.push(StoreGenesisVerdict::runtime(
            "G-01-concurrent-exclusion",
            excluded,
            if excluded {
                "second-rejected"
            } else {
                "UNEXPECTED"
            },
        ));
    }

    // ---- H: legacy compatibility ----
    {
        let sandbox = admitted_sandbox("h-v0");
        fs::write(sandbox.join(POINTER), format!("{STORE}\n1\n")).expect("v0 pointer");
        fs::write(sandbox.join(GEN_DIR).join("gen-1.snap"), b"AFP33LS0-legacy").expect("v0 gen");
        fs::write(sandbox.join(LOCK_NAME), b"child_role=writer\n").expect("lock");
        let provenance = classify_store_provenance(&sandbox, &request("h-v0")).expect("provenance");
        let replay = replay_genesis(&sandbox, &request("h-v0"));
        let no_fabrication = provenance == StoreProvenance::LegacyV0ReadOnly
            && replay.is_err_and(|e| e.code() == GNV::LegacyV0GenesisFabricationRejected.code());
        verdicts.push(StoreGenesisVerdict::runtime(
            "H-01-no-v0-genesis-fabrication",
            no_fabrication,
            provenance.as_str(),
        ));
    }
    {
        let sandbox = admitted_sandbox("h-v1");
        // P43: an existing legacy V1 head can only be planted through the
        // TEST_ONLY historical fixture, never through a protected commit.
        let key = af_audit_runtime::stream::AuditStreamKey::new(
            "boundary-p41-gate",
            "legacy",
            "retain-standard",
        )
        .expect("key");
        let state = af_audit_runtime::protected_transaction::ProtectedAppendState::new(
            af_audit_runtime::stream::AuditStream::new(key),
            af_audit_runtime::consumption::PermitConsumptionLedger::new(),
        );
        af_audit_runtime_testkit::publish_historical_v1_fixture(
            sandbox.clone(),
            STORE.to_string(),
            OWNER,
            &state,
            "tx-legacy",
        )
        .expect("legacy V1 fixture planted");
        let provenance = classify_store_provenance(&sandbox, &request("h-v1")).expect("provenance");
        verdicts.push(StoreGenesisVerdict::runtime(
            "H-02-legacy-v1-distinguished",
            provenance == StoreProvenance::ExistingValidLegacyV1Store,
            provenance.as_str(),
        ));
    }

    // ---- S: structural registry / matrix / forbidden inferences ----
    verdicts.push(StoreGenesisVerdict::structural(
        "S-01-gnv-registry",
        GNV::ALL.len() == super::EXPECTED_GNV_CODES,
        format!("{} GNV codes", GNV::ALL.len()),
    ));
    let faults = af_audit_runtime::p41_matrix::p41_fault_matrix();
    let threats = af_audit_runtime::p41_matrix::p41_threat_matrix();
    verdicts.push(StoreGenesisVerdict::structural(
        "S-02-matrix-dims",
        faults.len() == super::EXPECTED_FAULT_ROWS && threats.len() == super::EXPECTED_THREAT_ROWS,
        format!("{} faults x {} threats", faults.len(), threats.len()),
    ));
    verdicts.push(StoreGenesisVerdict::structural(
        "S-03-forbidden-inferences",
        forbidden_inference_codes().len() == 7,
        format!("{} forbidden inferences", forbidden_inference_codes().len()),
    ));

    // ---- P: independent process verdicts (child-identity sandboxes) ----
    {
        let sandbox = child_sandbox("p-init");
        let (ok, line) = run_child(&["initialize", sandbox.to_str().unwrap(), "p-init"]);
        verdicts.push(StoreGenesisVerdict::process(
            "P-01-child-initialize",
            ok && line.starts_with("P41_GENESIS"),
            line,
        ));
        let (ok, line) = run_child(&["replay", sandbox.to_str().unwrap(), "p-init"]);
        verdicts.push(StoreGenesisVerdict::process(
            "P-02-child-replay",
            ok && line.contains("GENESIS_IDEMPOTENT_REPLAY"),
            line,
        ));
    }
    {
        let sandbox = child_sandbox("p-fault");
        let (ok, line) = run_child(&[
            "fault",
            sandbox.to_str().unwrap(),
            "p-fault",
            "BEFORE_POINTER_PUBLICATION",
        ]);
        verdicts.push(StoreGenesisVerdict::process(
            "P-03-child-fault-barrier",
            ok && line.contains("result=GNV-022"),
            line,
        ));
        let (ok, line) = run_child(&["inspect", sandbox.to_str().unwrap(), "p-fault"]);
        verdicts.push(StoreGenesisVerdict::process(
            "P-04-child-inspect-non-fresh",
            ok && line.contains("fresh=false"),
            line,
        ));
    }

    // ---- I: evidence artifacts ----
    let corpus = root.join(
        "docs/implementation/drafts/runtime-store-genesis-admission/store-genesis-admission-oracle.json",
    );
    verdicts.push(StoreGenesisVerdict::evidence(
        "I-02-python-oracle-corpus",
        corpus.is_file(),
        corpus.display().to_string(),
    ));
    let probe_report = root.join("tools/release-probe/release-independent-probe-216.json");
    verdicts.push(StoreGenesisVerdict::evidence(
        "I-03-release-probe-report",
        probe_report.is_file(),
        probe_report.display().to_string(),
    ));
    let frozen = root.join(
        "docs/implementation/drafts/runtime-release-bootstrap-entry-closure/release-bootstrap-entry-oracle.json",
    );
    verdicts.push(StoreGenesisVerdict::evidence(
        "I-01-frozen-corpus",
        frozen.is_file(),
        frozen.display().to_string(),
    ));

    verdicts
}
