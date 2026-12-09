//! Real-process evidence for the development-acceptance publisher.
//!
//! Launch ids come from case id, role and a case-local sequence. PIDs are
//! recorded and are not part of the id. Publication uses an owned staging
//! directory; a failed or unsealed run is not loadable as published.

use af_audit_runtime::eev::EvidenceEpochViolation as Eev;
use af_audit_runtime::evidence_epoch::{
    AssertionObservation, CaseLocalSequencer, EvidencePublisher, FailurePoint, GenerationSpec,
    LaunchObservation, PublishedGeneration, logical_launch_id, sha256_hex, source_tree_identity,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

fn child_exe() -> &'static str {
    env!("CARGO_BIN_EXE_eev-observation-child")
}

fn temp_root(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = std::env::temp_dir().join(format!("eev-it-{label}-{nanos}"));
    fs::create_dir(&path).expect("temp");
    path
}

fn input_digest(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

fn spawn_observe(case_id: &str, scenario: &str, sequence: u32, token: &str) -> LaunchObservation {
    let child = Command::new(child_exe())
        .arg("observe")
        .arg(scenario)
        .arg(token)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    let pid = child.id();
    let output = child.wait_with_output().expect("wait");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8(output.stdout).expect("stdout");
    let stderr = String::from_utf8(output.stderr).expect("stderr");
    assert!(stdout.contains("code=OK"), "actual stdout missing");
    LaunchObservation::try_new(
        case_id,
        scenario,
        "observe",
        sequence,
        pid,
        &input_digest(token),
        &stdout,
        &stderr,
        0,
    )
    .expect("launch record")
}

fn spec_for(root_label: &str, generation_id: &str) -> (GenerationSpec, String) {
    let body = format!("marker.txt\t{root_label}\n");
    let tree = source_tree_identity(&[("marker.txt", root_label.as_bytes())]).expect("tree");
    let digest = sha256_hex(body.as_bytes());
    let spec = GenerationSpec::try_new(
        generation_id,
        "af141eaa",
        &tree,
        "rustc-test",
        root_label,
        &digest,
    )
    .expect("spec");
    (spec, body)
}

fn publish_one(root: &Path, generation_id: &str, case_id: &str) -> PublishedGeneration {
    let (spec, body) = spec_for(generation_id, generation_id);
    let mut publisher = EvidencePublisher::open(root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    let launch = spawn_observe(case_id, "scenario-one", 1, generation_id);
    let assertion = AssertionObservation::try_new(
        case_id,
        "exit",
        launch.logical_launch_id(),
        1,
        "exit=0",
        "exit=0",
        None,
    )
    .expect("assertion");
    publisher.record_launch(&launch).expect("record");
    publisher.record_assertion(&assertion).expect("bind");
    publisher.publish().expect("publish")
}

#[test]
fn eev_thirty_two_real_launches_keep_case_local_ids() {
    let root = temp_root("proc");
    let (spec, body) = spec_for("process-run", "eev-gen-process01");
    let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    let mut scenarios = Vec::new();
    let mut inputs = std::collections::BTreeSet::new();
    for index in 1..=24 {
        let scenario = format!("eev-s{index:02}");
        let case_id = format!("case-s{index:02}");
        let token = format!("input-{index:02}-a");
        let launch = spawn_observe(&case_id, &scenario, 1, &token);
        let expected = logical_launch_id(&case_id, "observe", 1).expect("id");
        assert_eq!(launch.logical_launch_id(), expected);
        assert!(launch.child_pid() > 0);
        inputs.insert(token);
        scenarios.push(scenario);
        let assertion = AssertionObservation::try_new(
            &case_id,
            "exit",
            launch.logical_launch_id(),
            1,
            "exit=0",
            "exit=0",
            None,
        )
        .expect("assertion");
        publisher.record_launch(&launch).expect("launch");
        publisher.record_assertion(&assertion).expect("assertion");
    }
    for index in 1..=8 {
        let scenario = format!("eev-s{index:02}");
        let case_id = format!("case-s{index:02}");
        let token = format!("input-{index:02}-b");
        let launch = spawn_observe(&case_id, &scenario, 2, &token);
        inputs.insert(token);
        publisher.record_launch(&launch).expect("second launch");
        let assertion = AssertionObservation::try_new(
            &case_id,
            "second",
            launch.logical_launch_id(),
            1,
            "exit=0",
            "exit=0",
            None,
        )
        .expect("assertion");
        publisher.record_assertion(&assertion).expect("assertion");
    }
    assert_eq!(scenarios.len(), 24);
    assert_eq!(inputs.len(), 32);
    let sealed = publisher.publish().expect("publish");
    assert_eq!(sealed.launch_count(), 32);
    assert_eq!(sealed.assertion_count(), 32);
    assert!(!sealed.logical_claim_is_power_loss());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_child_exit_failure_is_recorded_not_a_false_pass() {
    let output = Command::new(child_exe())
        .arg("reject-me")
        .stdin(Stdio::null())
        .output()
        .expect("spawn");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8(output.stderr).expect("stderr");
    assert!(stderr.contains("EEV_CHILD_REJECT"));
}

#[test]
fn eev_two_regenerations_keep_logical_ids() {
    let root = temp_root("regen");
    let first = publish_one(&root, "eev-gen-regen001", "case-a");
    let second = publish_one(&root, "eev-gen-regen002", "case-a");
    assert_ne!(first.generation_id(), second.generation_id());
    assert_eq!(first.launch_count(), 1);
    assert_eq!(second.launch_count(), 1);
    assert_eq!(
        logical_launch_id("case-a", "observe", 1).expect("id"),
        "eev-launch:case-a:observe:1"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_concurrent_generations_are_isolated() {
    let root = temp_root("conc");
    let root_a = root.clone();
    let root_b = root.clone();
    let (left, right) = thread::scope(|scope| {
        let first = scope.spawn(move || publish_one(&root_a, "eev-gen-conc0001", "case-a"));
        let second = scope.spawn(move || publish_one(&root_b, "eev-gen-conc0002", "case-b"));
        (
            first.join().expect("thread"),
            second.join().expect("thread"),
        )
    });
    assert_eq!(
        PublishedGeneration::load(&root, left.generation_id())
            .expect("load a")
            .launch_count(),
        1
    );
    assert_eq!(
        PublishedGeneration::load(&root, right.generation_id())
            .expect("load b")
            .launch_count(),
        1
    );
    let (spec, _) = spec_for("collision", "eev-gen-conc0001");
    let error = EvidencePublisher::open(&root, spec).expect_err("collision");
    assert_eq!(error.code(), Eev::RepublishReusedIdentity);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_duplicate_logical_launch_rejected() {
    let root = temp_root("dup");
    let (spec, body) = spec_for("dup", "eev-gen-dup00001");
    let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    let launch = spawn_observe("case-a", "eev-s01", 1, "dup-input");
    publisher.record_launch(&launch).expect("first");
    let error = publisher.record_launch(&launch).expect_err("dup");
    assert_eq!(error.code(), Eev::CaseLocalCounterReinitialized);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_shared_launch_requires_group() {
    let root = temp_root("share");
    let (spec, body) = spec_for("share", "eev-gen-share001");
    let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    let launch = spawn_observe("case-a", "eev-s01", 1, "share-input");
    let first = AssertionObservation::try_new(
        "case-a",
        "exit",
        launch.logical_launch_id(),
        1,
        "exit=0",
        "exit=0",
        None,
    )
    .expect("a1");
    let second = AssertionObservation::try_new(
        "case-a",
        "code",
        launch.logical_launch_id(),
        1,
        "code=OK",
        "code=OK",
        None,
    )
    .expect("a2");
    publisher.record_launch(&launch).expect("launch");
    publisher.record_assertion(&first).expect("first");
    publisher.record_assertion(&second).expect("second");
    let error = publisher.publish().expect_err("group");
    assert_eq!(error.code(), Eev::SharedExecutionUndisclosed);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_missing_actual_rejected() {
    let error = AssertionObservation::try_new(
        "case-a",
        "exit",
        "eev-launch:case-a:observe:1",
        1,
        "exit=0",
        "",
        None,
    )
    .expect_err("actual");
    assert_eq!(error.code(), Eev::MissingActual);
}

#[test]
fn eev_latest_alias_rejected() {
    let root = temp_root("latest");
    let error = PublishedGeneration::load(&root, "latest").expect_err("latest");
    assert_eq!(error.code(), Eev::UnnamedLatestConsumed);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_source_identity_required() {
    let digest = "ab".repeat(32);
    let error = GenerationSpec::try_new(
        "eev-gen-headonly",
        &digest,
        &digest,
        "rustc",
        "run",
        &digest,
    )
    .expect_err("head");
    assert_eq!(error.code(), Eev::HeadOnlySourceIdentityRejected);
}

#[test]
fn eev_validator_skip_fails_closed() {
    let root = temp_root("skip");
    let (spec, body) = spec_for("skip", "eev-gen-skip0001");
    let mut publisher = EvidencePublisher::open(&root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    publisher
        .arm_failure(FailurePoint::BeforeOracleCompare)
        .expect("arm");
    publisher
        .record_launch(&spawn_observe("case-a", "eev-s01", 1, "skip"))
        .expect("launch");
    let error = publisher.publish().expect_err("skip");
    assert_eq!(error.code(), Eev::ValidatorSkipped);
    assert!(PublishedGeneration::load(&root, "eev-gen-skip0001").is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn eev_publisher_stays_inside_run_root() {
    let error = GenerationSpec::try_new(
        "../escape",
        "af141eaa",
        &"ab".repeat(32),
        "rustc",
        "run",
        &"cd".repeat(32),
    )
    .expect_err("escape");
    assert_eq!(error.code(), Eev::MissingGenerationId);
}

#[test]
fn eev_sequencer_is_stable_under_interleaving() {
    let mut direct = CaseLocalSequencer::new();
    let expected_a = direct.next_sequence("case-a").expect("a");
    let expected_b = direct.next_sequence("case-b").expect("b");
    let expected_a2 = direct.next_sequence("case-a").expect("a2");
    let (left, right) = thread::scope(|scope| {
        let first = scope.spawn(|| {
            let mut sequencer = CaseLocalSequencer::new();
            sequencer.next_sequence("case-a").expect("a")
        });
        let second = scope.spawn(|| {
            let mut sequencer = CaseLocalSequencer::new();
            sequencer.next_sequence("case-b").expect("b")
        });
        (first.join().expect("t"), second.join().expect("t"))
    });
    assert_eq!(left, expected_a);
    assert_eq!(right, expected_b);
    assert_eq!(expected_a2, 2);
    assert_eq!(expected_a, 1);
}

#[test]
fn p47_0_spawn_seq_is_per_case_in_existing_harness() {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for relative in [
        "crates/af-audit-runtime/tests/p46_cross_process_race.rs",
        "crates/af-audit-runtime/tests/p47_authority_boundary.rs",
    ] {
        let text = fs::read_to_string(repo.join(relative)).expect("harness");
        let spawn_line = text
            .lines()
            .find(|line| line.contains("static SPAWN_SEQ"))
            .unwrap_or("");
        assert!(
            spawn_line.contains("BTreeMap<String, u32>"),
            "{relative} SPAWN_SEQ must be a per-case map, got {spawn_line}"
        );
        assert!(
            !spawn_line.contains("AtomicU64"),
            "{relative} SPAWN_SEQ must not be a global atomic"
        );
    }
}

trait NoPowerLoss {
    fn logical_claim_is_power_loss(&self) -> bool;
}

impl NoPowerLoss for PublishedGeneration {
    fn logical_claim_is_power_loss(&self) -> bool {
        PublishedGeneration::power_loss_durability_verified()
    }
}

const INPUT_FILES: &[&str] = &[
    "crates/af-audit-runtime/src/eev.rs",
    "crates/af-audit-runtime/src/evidence_epoch.rs",
    "crates/af-audit-runtime/src/evidence_epoch_matrix.rs",
    "crates/af-audit-runtime/src/bin/eev_observation_child.rs",
    "crates/af-audit-runtime/Cargo.toml",
    "Cargo.lock",
    "tools/evidence-epoch-publication-validator.py",
    "tools/evidence-epoch-publication-oracle.py",
    "crates/af-spec/src/runtime_evidence_epoch_publication/mod.rs",
    "crates/af-spec/src/runtime_evidence_epoch_publication/projection.rs",
    "crates/af-spec/Cargo.toml",
    "crates/af-audit-runtime/tests/evidence_epoch_publication.rs",
    "crates/af-spec/src/bin/spec-check.rs",
];

const PINNED_FILES: &[&str] = &[
    "docs/implementation/P47-FINAL-REPORT.md",
    "docs/implementation/P48-ISOLATION-RESULTS.md",
    "docs/implementation/P49-PREFLIGHT-REPORT.md",
    "docs/implementation/evidence/p46-oracle-execution-bindings.v2.json",
    "docs/implementation/P46-EVIDENCE-REPAIR-AUDIT.md",
    "docs/implementation/P48-PERMISSION-GATE-RECORD.md",
    "docs/implementation/P49-AUTHORIZATION-GAP-REPORT.md",
    "crates/af-audit-runtime/src/cmv.rs",
    "tools/p46-evidence-binding-validator.py",
    "tools/p47-authority-boundary-validator.py",
    "tools/p48-isolation-validator.py",
    "Cargo.lock",
    "docs/implementation/P48-IDENTITY-OBJECT-OPERATION-MATRIX.md",
    "docs/implementation/P49-CODE-READINESS.md",
    "docs/implementation/P49-INHERITED-EVIDENCE-REGISTER.md",
    "crates/af-audit-runtime/src/dlv.rs",
    "tools/p48-governance-reconciliation-validator.py",
    "docs/implementation/P48-EVIDENCE-AND-SCOPE-ERRATA.md",
    "docs/implementation/P48-RECONCILIATION-TERMINAL-REPORT.md",
    "docs/implementation/P49-VM-AUTHORIZATION-PACKET-PENDING.md",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn prepare_owned_dir(dir: &Path) {
    let marker = dir.join("OWNED_BY_EVIDENCE_EPOCH.txt");
    if dir.exists() {
        let text = fs::read_to_string(&marker).unwrap_or_default();
        assert!(
            text.contains("evidence-epoch-publication"),
            "refusing to replace an evidence directory this phase does not own: {}",
            dir.display()
        );
        let preserved = dir.join("runs").join("eev-gen-canonical01.published");
        assert!(
            preserved.is_dir(),
            "refusing to emit a new generation without the prior published generation"
        );
    } else {
        fs::create_dir_all(dir).expect("emit dir");
    }
    fs::write(
        &marker,
        "evidence-epoch-publication owned staging; not a historical evidence tree\n",
    )
    .expect("marker");
}

fn publish_canonical(root: &Path, repo: &Path) -> (usize, usize) {
    let mut owned = Vec::new();
    for relative in INPUT_FILES {
        let bytes = fs::read(repo.join(relative)).unwrap_or_else(|error| {
            panic!("input file {relative} missing: {error}");
        });
        owned.push(((*relative).to_string(), bytes));
    }
    let entries: Vec<(&str, &[u8])> = owned
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    let tree = source_tree_identity(&entries).expect("tree");
    let mut lines = Vec::new();
    for (path, bytes) in &entries {
        lines.push(format!("{path}\t{}\t{}", sha256_hex(bytes), bytes.len()));
    }
    lines.sort();
    let body = lines.join("\n");
    let digest = sha256_hex(body.as_bytes());
    let spec = GenerationSpec::try_new(
        "eev-gen-final0001",
        "af141eaa",
        &tree,
        "rustc-1.96.1",
        "evidence-epoch-emit",
        &digest,
    )
    .expect("spec");
    let mut publisher = EvidencePublisher::open(root, spec).expect("open");
    publisher.stage_input_manifest(&body).expect("input");
    let mut scenarios = std::collections::BTreeSet::new();
    let mut inputs = std::collections::BTreeSet::new();
    for index in 1..=24 {
        let scenario = format!("eev-s{index:02}");
        let case_id = format!("case-s{index:02}");
        let token = format!("input-{index:02}-a");
        let launch = spawn_observe(&case_id, &scenario, 1, &token);
        let assertion = AssertionObservation::try_new(
            &case_id,
            "exit",
            launch.logical_launch_id(),
            1,
            "exit=0",
            "exit=0",
            None,
        )
        .expect("assertion");
        publisher.record_launch(&launch).expect("launch");
        publisher.record_assertion(&assertion).expect("assertion");
        scenarios.insert(scenario);
        inputs.insert(token);
    }
    for index in 1..=8 {
        let scenario = format!("eev-s{index:02}");
        let case_id = format!("case-s{index:02}");
        let token = format!("input-{index:02}-b");
        let launch = spawn_observe(&case_id, &scenario, 2, &token);
        let assertion = AssertionObservation::try_new(
            &case_id,
            "second",
            launch.logical_launch_id(),
            1,
            "exit=0",
            "exit=0",
            None,
        )
        .expect("assertion");
        publisher.record_launch(&launch).expect("launch");
        publisher.record_assertion(&assertion).expect("assertion");
        inputs.insert(token);
    }
    let sealed = publisher.publish().expect("publish");
    assert_eq!(sealed.launch_count(), 32);
    (scenarios.len(), inputs.len())
}

fn rewrite_digest(published: &Path, name: &str) {
    let bytes = fs::read(published.join(name)).expect("artifact");
    let mut manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(published.join("manifest.json")).expect("manifest"),
    )
    .expect("json");
    for artifact in manifest["artifacts"].as_array_mut().expect("artifacts") {
        if artifact["name"] == name {
            artifact["sha256"] = serde_json::json!(sha256_hex(&bytes));
            artifact["bytes"] = serde_json::json!(bytes.len());
        }
    }
    fs::write(
        published.join("manifest.json"),
        serde_json::to_string(&manifest).expect("manifest"),
    )
    .expect("write manifest");
}

fn fixture_publish(root: &Path, generation_id: &str) {
    let (spec, body) = spec_for(generation_id, generation_id);
    let mut publisher = EvidencePublisher::open(root, spec).expect("fixture open");
    publisher
        .stage_input_manifest(&body)
        .expect("fixture input");
    let launch = spawn_observe("case-a", "eev-s01", 1, generation_id);
    let assertion = AssertionObservation::try_new(
        "case-a",
        "exit",
        launch.logical_launch_id(),
        1,
        "exit=0",
        "exit=0",
        None,
    )
    .expect("fixture assertion");
    publisher.record_launch(&launch).expect("fixture launch");
    publisher
        .record_assertion(&assertion)
        .expect("fixture bind");
    publisher.publish().expect("fixture publish");
}

#[test]
fn eev_emit_canonical_bundle() {
    if std::env::var("AF_EEV_EMIT").ok().as_deref() != Some("1") {
        return;
    }
    let repo = repo_root();
    let emit = repo.join("docs/implementation/evidence/evidence-epoch-logs");
    prepare_owned_dir(&emit);
    let (scenarios, inputs) = publish_canonical(&emit, &repo);
    let concurrent_root = temp_root("emit-conc");
    thread::scope(|scope| {
        let left = concurrent_root.clone();
        let right = concurrent_root.clone();
        scope.spawn(move || publish_one(&left, "eev-gen-emitconc1", "case-a"));
        scope.spawn(move || publish_one(&right, "eev-gen-emitconc2", "case-b"));
    });
    let concurrent_generations = ["eev-gen-emitconc1", "eev-gen-emitconc2"]
        .into_iter()
        .filter(|generation| PublishedGeneration::load(&concurrent_root, generation).is_ok())
        .count();
    let _ = fs::remove_dir_all(&concurrent_root);
    let validator = repo.join("tools/evidence-epoch-publication-validator.py");
    let status = Command::new("python3")
        .arg("-I")
        .arg(&validator)
        .arg("--root")
        .arg(&emit)
        .arg("--generation")
        .arg("eev-gen-final0001")
        .status()
        .expect("validator");
    assert!(
        status.success(),
        "independent validator rejected the canonical generation"
    );
    let mut files = serde_json::Map::new();
    for relative in PINNED_FILES {
        let bytes = fs::read(repo.join(relative))
            .unwrap_or_else(|error| panic!("pinned file {relative} missing: {error}"));
        files.insert(
            (*relative).to_string(),
            serde_json::Value::String(sha256_hex(&bytes)),
        );
    }
    let pins = serde_json::json!({
        "files": files,
        "ordered": PINNED_FILES,
    });
    fs::write(
        emit.join("historical-pins.json"),
        serde_json::to_string_pretty(&pins).expect("pins"),
    )
    .expect("write pins");
    let summary = serde_json::json!({
        "generation_id": "eev-gen-final0001",
        "scenarios": scenarios,
        "inputs": inputs,
        "launches": 32,
        "assertions": 32,
        "concurrent_generations": concurrent_generations,
        "validator_exit": status.code().unwrap_or(1),
        "release_readiness": "RELEASE_BLOCKED",
        "power_loss_durability_verified": false,
        "hostile_same_uid_protection_verified": false,
    });
    fs::write(
        emit.join("process-summary.json"),
        serde_json::to_string_pretty(&summary).expect("summary"),
    )
    .expect("write summary");
    if emit.join("fixture-index.json").is_file() {
        return;
    }
    let fixtures = [
        ("fixtures/mixed-sidecar", "eev-gen-mixed0001", "EEV-025"),
        ("fixtures/digest-mismatch", "eev-gen-digest001", "EEV-018"),
        ("fixtures/extra-file", "eev-gen-extra0001", "EEV-019"),
        ("fixtures/inflated-count", "eev-gen-inflate01", "EEV-050"),
        ("fixtures/staging-only", "eev-gen-staging01", "EEV-033"),
    ];
    let mut index = Vec::new();
    for (relative, generation_id, expected) in fixtures {
        let root = emit.join(relative);
        fs::create_dir_all(&root).expect("fixture root");
        fixture_publish(&root, generation_id);
        let published = root.join("runs").join(format!("{generation_id}.published"));
        match expected {
            "EEV-025" => {
                let sidecar = published.join("sidecar.json");
                let text = fs::read_to_string(&sidecar)
                    .expect("sidecar")
                    .replace(generation_id, "eev-gen-other0001");
                fs::write(&sidecar, text).expect("rewrite sidecar");
                rewrite_digest(&published, "sidecar.json");
            }
            "EEV-018" => {
                let ledger = published.join("ledger.json");
                let text = fs::read_to_string(&ledger).expect("ledger");
                fs::write(&ledger, format!("{text}\n")).expect("tamper ledger");
            }
            "EEV-019" => {
                fs::write(published.join("extra.txt"), "extra\n").expect("extra");
            }
            "EEV-050" => {
                let ledger_path = published.join("ledger.json");
                let mut ledger: serde_json::Value =
                    serde_json::from_str(&fs::read_to_string(&ledger_path).expect("ledger"))
                        .expect("ledger json");
                ledger["launch_count"] = serde_json::json!(99);
                fs::write(
                    &ledger_path,
                    serde_json::to_string(&ledger).expect("ledger"),
                )
                .expect("write ledger");
                rewrite_digest(&published, "ledger.json");
            }
            "EEV-033" => {
                let staging = root.join("runs").join(format!("{generation_id}.staging"));
                fs::rename(&published, &staging).expect("rename to staging");
            }
            _ => panic!("unknown fixture"),
        }
        let error = PublishedGeneration::load(&root, generation_id).expect_err(expected);
        assert_eq!(error.code().code(), expected, "{generation_id}");
        index.push(serde_json::json!({
            "root": relative,
            "generation_id": generation_id,
            "expected_code": expected,
        }));
    }
    fs::write(
        emit.join("fixture-index.json"),
        serde_json::to_string_pretty(&serde_json::json!({ "fixtures": index })).expect("index"),
    )
    .expect("write index");
}

fn spawn_worker(
    root: &Path,
    generation: &str,
    role: &str,
    inject: Option<&str>,
) -> std::process::Output {
    let mut command = Command::new(std::env::current_exe().expect("test exe"));
    command
        .arg("--exact")
        .arg("eev_process_worker")
        .arg("--test-threads=1")
        .env("AF_EEV_WORKER", role)
        .env("AF_EEV_ROOT", root)
        .env("AF_EEV_GEN", generation)
        .env_remove("AF_EEV_INJECT_SYNC_FAILURE")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(kind) = inject {
        command.env("AF_EEV_INJECT_SYNC_FAILURE", kind);
    }
    command.output().expect("worker spawns")
}

#[test]
fn eev_process_worker() {
    let Ok(role) = std::env::var("AF_EEV_WORKER") else {
        return;
    };
    let root = PathBuf::from(std::env::var("AF_EEV_ROOT").expect("root"));
    let generation = std::env::var("AF_EEV_GEN").expect("generation");
    let result_path = root.join(format!("{generation}.{role}.result.json"));
    let outcome = match role.as_str() {
        "publish" | "publish-file-sync" | "publish-dir-sync" => {
            let (spec, body) = spec_for(&generation, &generation);
            match EvidencePublisher::open(&root, spec) {
                Err(error) => Err(error.to_string()),
                Ok(mut publisher) => {
                    if let Err(error) = publisher.stage_input_manifest(&body) {
                        Err(error.to_string())
                    } else if let Err(error) =
                        publisher.record_launch(&spawn_observe("case-a", "eev-s01", 1, &generation))
                    {
                        Err(error.to_string())
                    } else {
                        let launch_id = logical_launch_id("case-a", "observe", 1).expect("id");
                        let assertion = AssertionObservation::try_new(
                            "case-a", "exit", &launch_id, 1, "exit=0", "exit=0", None,
                        )
                        .expect("assertion");
                        if let Err(error) = publisher.record_assertion(&assertion) {
                            Err(error.to_string())
                        } else {
                            match publisher.publish() {
                                Ok(sealed) => Ok(sealed.generation_id().to_string()),
                                Err(error) => Err(error.to_string()),
                            }
                        }
                    }
                }
            }
        }
        "hold" => {
            let (spec, body) = spec_for(&generation, &generation);
            let mut publisher = EvidencePublisher::open(&root, spec).expect("hold open");
            publisher.stage_input_manifest(&body).expect("hold input");
            fs::write(root.join("holding"), "1").expect("marker");
            std::thread::sleep(std::time::Duration::from_secs(30));
            Ok("held".to_string())
        }
        "load" => match PublishedGeneration::load(&root, &generation) {
            Ok(sealed) => Ok(format!("loaded:{}", sealed.launch_count())),
            Err(error) => Err(error.to_string()),
        },
        other => Err(format!("unknown role {other}")),
    };
    let published = root
        .join("runs")
        .join(format!("{generation}.published"))
        .is_dir();
    let staging = root
        .join("runs")
        .join(format!("{generation}.staging"))
        .is_dir();
    fs::write(
        &result_path,
        serde_json::to_string_pretty(&serde_json::json!({
            "role": role,
            "ok": outcome.is_ok(),
            "detail": outcome
                .as_ref()
                .map_or_else(|error| error.as_str(), String::as_str),
            "published_dir": published,
            "staging_dir": staging,
        }))
        .expect("result"),
    )
    .expect("write result");
    if outcome.is_err() {
        std::process::exit(1);
    }
}

#[test]
fn eev_process_publication_boundaries() {
    let root = temp_root("proc-boundary");
    let different_a = spawn_worker(&root, "eev-gen-proca001", "publish", None);
    let different_b = spawn_worker(&root, "eev-gen-procb001", "publish", None);
    assert!(different_a.status.success(), "process A publish");
    assert!(different_b.status.success(), "process B publish");
    let load_a = spawn_worker(&root, "eev-gen-proca001", "load", None);
    assert!(load_a.status.success(), "independent load of A");

    let collide_root = temp_root("proc-collide");
    let left = spawn_worker(&collide_root, "eev-gen-collide01", "publish", None);
    let right = spawn_worker(&collide_root, "eev-gen-collide01", "publish", None);
    let collide_codes = [left.status.code(), right.status.code()];
    assert!(
        collide_codes.contains(&Some(0)) && collide_codes.contains(&Some(1)),
        "same generation id must have one success and one failure, got {collide_codes:?}"
    );
    assert!(PublishedGeneration::load(&collide_root, "eev-gen-collide01").is_ok());

    let crash_root = temp_root("proc-crash");
    let mut held = Command::new(std::env::current_exe().expect("exe"))
        .arg("--exact")
        .arg("eev_process_worker")
        .arg("--test-threads=1")
        .env("AF_EEV_WORKER", "hold")
        .env("AF_EEV_ROOT", &crash_root)
        .env("AF_EEV_GEN", "eev-gen-crash001")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("hold spawns");
    for _ in 0..100 {
        if crash_root.join("holding").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(
        crash_root.join("holding").exists(),
        "holder did not reach staging"
    );
    held.kill().expect("kill holder");
    let _ = held.wait();
    assert!(PublishedGeneration::load(&crash_root, "eev-gen-crash001").is_err());
    assert!(
        !crash_root
            .join("runs")
            .join("eev-gen-crash001.published")
            .exists()
    );
    let survivor = spawn_worker(&crash_root, "eev-gen-surv0001", "publish", None);
    assert!(
        survivor.status.success(),
        "survivor publish after peer crash"
    );
    assert!(PublishedGeneration::load(&crash_root, "eev-gen-surv0001").is_ok());

    let file_root = temp_root("proc-file-sync");
    let file_fail = spawn_worker(&file_root, "eev-gen-filesync1", "publish", Some("file"));
    assert_eq!(file_fail.status.code(), Some(1));
    assert!(PublishedGeneration::load(&file_root, "eev-gen-filesync1").is_err());
    assert!(
        !file_root
            .join("runs")
            .join("eev-gen-filesync1.published")
            .exists()
    );

    let dir_root = temp_root("proc-dir-sync");
    let dir_fail = spawn_worker(&dir_root, "eev-gen-dirsync01", "publish", Some("dir"));
    let dir_published = dir_root
        .join("runs")
        .join("eev-gen-dirsync01.published")
        .is_dir();
    let dir_loadable = PublishedGeneration::load(&dir_root, "eev-gen-dirsync01").is_ok();
    let note = dir_root.join("runs").join("eev-gen-dirsync01.publish-note");
    let observation_dir =
        repo_root().join("docs/implementation/evidence/evidence-epoch-logs/process-boundaries");
    fs::create_dir_all(&observation_dir).expect("observation dir");
    fs::write(
        observation_dir.join("boundary-observation.json"),
        serde_json::json!({
            "file_sync_exit": file_fail.status.code(),
            "file_sync_loadable": false,
            "dir_sync_exit": dir_fail.status.code(),
            "dir_sync_published_dir": dir_published,
            "dir_sync_loadable": dir_loadable,
            "dir_sync_note": fs::read_to_string(&note).unwrap_or_default(),
            "logical_commit_point": "rename of <id>.staging to <id>.published",
            "power_loss_durability_verified": false,
        })
        .to_string(),
    )
    .expect("observation");
    assert_eq!(
        dir_fail.status.code(),
        Some(0),
        "dir sync failure is after the rename commit"
    );
    assert!(
        dir_published && dir_loadable,
        "loader accepts a renamed generation"
    );
    assert!(
        note.is_file(),
        "directory sync failure is recorded beside the generation"
    );

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&collide_root);
    let _ = fs::remove_dir_all(&crash_root);
    let _ = fs::remove_dir_all(&file_root);
    let _ = fs::remove_dir_all(&dir_root);
}
