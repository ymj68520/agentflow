//! P41 partial-genesis and controlled child-termination recovery (CG-01..CG-12,
//! AF-PHASE-P41-EXECUTION@1 §11). Deterministic phase barriers run through the
//! independent `p41-genesis-child`; a second process then proves the partial
//! namespace is never rebuilt as a fresh store. The one real SIGKILL case runs
//! only under the explicit AF_P34_ENABLE_CRASH_EXPERIMENT gate and reports an
//! honest skip otherwise.

mod p41_common;

use af_audit_runtime::durable::crash::crash_experiment_enabled;
use af_audit_runtime::gnv::GenesisNamespaceViolation as GNV;
use p41_common::*;
use std::io::Read;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

fn child(args: &[&str]) -> (i32, String) {
    let output = Command::new(genesis_child_exe())
        .args(args)
        .output()
        .expect("p41 genesis child runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    )
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split_whitespace()
        .find_map(|token| token.strip_prefix(&format!("{key}=")))
        .unwrap_or("")
}

/// CG-01..CG-08: each interrupted barrier leaves a non-fresh, recovery-routed
/// namespace, and a second initializer cannot rebuild it as a new store.
#[test]
fn cg01_08_interrupted_barriers_are_never_fresh() {
    let cases = [
        ("cg01", "BEFORE_LOCK_OBJECT_CREATION", true),
        ("cg02", "AFTER_LOCK_OBJECT_CREATION", false),
        ("cg03", "AFTER_OWNER_IDENTITY_BINDING", false),
        ("cg04", "DURING_TEMPORARY_FILE_WRITE", false),
        ("cg05", "AFTER_GENERATION_PUBLICATION", false),
        ("cg06", "BEFORE_POINTER_PUBLICATION", false),
        ("cg07", "AFTER_POINTER_PUBLICATION", false),
        ("cg08", "AFTER_SYNC_BEFORE_GENESIS_ACK", false),
    ];
    for (run, barrier, stays_fresh) in cases {
        let root = admitted_sandbox(run);
        let (code, line) = child(&["fault", root.to_str().unwrap(), run, barrier]);
        assert_eq!(code, 0, "{run}: {line}");
        assert!(line.starts_with("P41_FAULT"), "{run}: {line}");
        assert_eq!(field(&line, "result"), gnv_barrier_code(barrier));
        assert_eq!(field(&line, "fresh"), stays_fresh.to_string());

        // A second process inspecting the namespace must not treat it as fresh
        // once any durable material exists.
        let (_, inspect) = child(&["inspect", root.to_str().unwrap(), run]);
        assert!(inspect.starts_with("P41_STATE"), "{run}: {inspect}");
        if !stays_fresh {
            assert_eq!(field(&inspect, "fresh"), "false", "{run}: {inspect}");
            // The fresh admission gate refuses the partial namespace.
            let err = af_audit_runtime::durable::genesis::admit_fresh_genesis(
                &root,
                &request(run),
                writer_record(run),
            )
            .expect_err("partial namespace cannot be re-genesis'd");
            assert!(err.code().starts_with("GNV-"), "{run}: {}", err.code());
        }
    }
}

/// The expected injected diagnostic for each barrier (mirrors the child enum).
fn gnv_barrier_code(barrier: &str) -> &'static str {
    use af_audit_runtime::durable::genesis::GenesisFaultPoint::*;
    let fault = match barrier {
        "BEFORE_LOCK_OBJECT_CREATION" => BeforeLockObjectCreation,
        "AFTER_LOCK_OBJECT_CREATION" => AfterLockObjectCreation,
        "AFTER_OWNER_IDENTITY_BINDING" => AfterOwnerIdentityBinding,
        "DURING_TEMPORARY_FILE_WRITE" => DuringTemporaryFileWrite,
        "AFTER_GENERATION_PUBLICATION" => AfterGenerationPublication,
        "BEFORE_POINTER_PUBLICATION" => BeforePointerPublication,
        "AFTER_POINTER_PUBLICATION" => AfterPointerPublication,
        "AFTER_SYNC_BEFORE_GENESIS_ACK" => AfterSyncBeforeGenesisAck,
        _ => unreachable!("unmapped barrier {barrier}"),
    };
    fault.injected_code().code()
}

/// CG-09: a genesis that reaches the ACK is fully recoverable.
#[test]
fn cg09_completed_genesis_is_recoverable() {
    let root = admitted_sandbox("cg09");
    let (code, line) = child(&["initialize", root.to_str().unwrap(), "cg09"]);
    assert_eq!(code, 0, "{line}");
    assert!(line.starts_with("P41_GENESIS"));
    let (_, inspect) = child(&["inspect", root.to_str().unwrap(), "cg09"]);
    assert_eq!(field(&inspect, "phase"), "GENESIS_RECOVERABLE");
}

/// CG-10/CG-11: a second process takeover and same-request retry return the
/// identical genesis identity rather than a second store.
#[test]
fn cg10_11_second_process_replay_is_idempotent() {
    let root = admitted_sandbox("cg1011");
    let (_, init) = child(&["initialize", root.to_str().unwrap(), "cg1011"]);
    let first_genesis = field(&init, "genesis");
    assert_eq!(first_genesis.len(), 64);
    let (code, replay) = child(&["replay", root.to_str().unwrap(), "cg1011"]);
    assert_eq!(code, 0, "{replay}");
    assert_eq!(field(&replay, "verdict"), "GENESIS_IDEMPOTENT_REPLAY");
    assert_eq!(field(&replay, "genesis"), first_genesis);
    assert_eq!(field(&replay, "gen"), "1", "no second generation");
}

/// CG-12: a second process with different material cannot overwrite genesis.
#[test]
fn cg12_different_material_retry_conflicts() {
    let root = admitted_sandbox("cg12");
    let (code, _) = child(&["initialize", root.to_str().unwrap(), "cg12"]);
    assert_eq!(code, 0);
    let conflicting = request_with_material("cg12", "cg12|different-material");
    let err = af_audit_runtime::durable::genesis::replay_genesis(&root, &conflicting)
        .expect_err("different material conflicts");
    assert_eq!(err.code(), GNV::DifferentRequestSameStoreConflict.code());
}

/// Real controlled termination of an owned child holding the genesis lock.
/// Runs only with the explicit crash-experiment gate; otherwise the SIGKILL
/// portion is skipped honestly while the lock-state precondition is verified.
#[test]
fn cg_sigkill_of_owned_lock_holder_is_gated() {
    let root = admitted_sandbox("cgkill");
    let mut process = Command::new(genesis_child_exe())
        .args(["hold-lock", root.to_str().unwrap(), "cgkill"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn hold-lock child");
    let mut buf = [0u8; 128];
    let n = process
        .stdout
        .as_mut()
        .expect("stdout")
        .read(&mut buf)
        .expect("read phase line");
    let line = String::from_utf8_lossy(&buf[..n]);
    assert!(line.contains("P41_PHASE LOCK_HELD"), "{line}");
    assert!(root.join(LOCK_NAME).exists());

    if !crash_experiment_enabled() {
        eprintln!("cg SIGKILL skipped: AF_P34_ENABLE_CRASH_EXPERIMENT not set");
        // Graceful shutdown path still proves clean lock retention.
        drop(process.stdin.take());
        let status = process.wait().expect("child exits on stdin close");
        assert!(status.success());
        assert!(root.join(LOCK_NAME).exists(), "lock retained after exit");
        return;
    }
    process.kill().expect("verified owned child is signalled");
    let status = process.wait().expect("reap child");
    assert!(status.signal().is_some(), "terminated by signal");
    // The surviving lock means recovery routes to a non-fresh namespace.
    let (_, inspect) = child(&["inspect", root.to_str().unwrap(), "cgkill"]);
    assert_eq!(field(&inspect, "fresh"), "false");
}
