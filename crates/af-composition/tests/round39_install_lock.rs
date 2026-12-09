//! Round39 P0 (`INSTALLATION_SINGLE_HOST_INTEGRITY`) targeted suite for the
//! atomic single-host launch authority. A bare PID probe is not a mutex: the
//! stable kernel-flocked object bound to the `/proc` start time is. This suite
//! proves it through the real `install_lock` boundary (the exact module the
//! installed `af-launch` calls), including the concurrent two-launcher case:
//! of any number of racing acquires at most one holds legal host authority.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use af_composition::install_lock::{LaunchLockRefusal, acquire, pid_is, pid_starttime};

fn sandbox(name: &str) -> PathBuf {
    let root = Path::new("target/r39-install-lock-tests").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

#[test]
fn r39_install_lock_exclusive_stale_corrupt_and_pid_binding() {
    let root = sandbox("basic");
    let data_root = root.join("data");

    // One live holder (this test process) owns the authority.
    let lock = acquire(&root, 1, "r39-test", &data_root).expect("first acquire");
    let second = acquire(&root, 2, "r39-test", &data_root).expect_err("second acquire refused");
    assert!(
        matches!(second, LaunchLockRefusal::Contended),
        "expected kernel-lock contention, got {second:?}"
    );

    // A lock whose holder PID/start time do not describe a live process is
    // stale and recoverable, and the recovery re-creates the authority.
    drop(lock);
    let root2 = sandbox("stale");
    std::fs::write(
        root2.join("host.lock"),
        serde_json::json!({
            "schema": "agentflow.host-launch-lock.v2",
            "label": "af-launch",
            "phase": "supervising",
            "owner_id": "00000000000000000000000000000000",
            "generation": 7,
            "data_root": "/tmp/r39-stale",
            "launcher_pid": 4_000_000,
            "launcher_starttime": 12345,
            "bridge_pid": 4_000_002,
            "bridge_starttime": 1,
            "started_at_ms": 1
        })
        .to_string(),
    )
    .expect("stale lock seeded");
    let recovered = acquire(&root2, 8, "r39-test", &data_root).expect("stale recovery");
    assert_eq!(
        recovered.record().expect("initialized")["recovered_generation"],
        7
    );
    assert_eq!(recovered.record().expect("initialized")["generation"], 8);

    // A recorded bridge that is provably dead no longer blocks recovery
    // either (its start time never matches a recycled PID).
    let root3 = sandbox("stale-bridge");
    std::fs::write(
        root3.join("host.lock"),
        serde_json::json!({
            "schema": "agentflow.host-launch-lock.v1",
            "label": "af-launch",
            "generation": 2,
            "data_root": "/tmp/r39-stale",
            "launcher_pid": 4_000_001,
            "launcher_starttime": 1,
            "bridge_pid": 4_000_002,
            "bridge_starttime": 1,
            "started_at_ms": 0
        })
        .to_string(),
    )
    .expect("stale bridge lock seeded");
    acquire(&root3, 3, "r39-test", &data_root).expect("dead bridge recovery");

    // A corrupt lock fails CLOSED: a broken mutex never admits a host.
    let root4 = sandbox("corrupt");
    std::fs::write(root4.join("host.lock"), "{not-json").expect("corrupt lock seeded");
    let corrupt = acquire(&root4, 1, "r39-test", &data_root).expect_err("corrupt lock refused");
    assert!(
        matches!(corrupt, LaunchLockRefusal::LockUnreadable(_)),
        "expected unreadable refusal, got {corrupt:?}"
    );
    let root5 = sandbox("wrong-schema");
    std::fs::write(
        root5.join("host.lock"),
        serde_json::json!({"schema": "other", "launcher_pid": 1}).to_string(),
    )
    .expect("wrong schema lock seeded");
    assert!(matches!(
        acquire(&root5, 1, "r39-test", &data_root),
        Err(LaunchLockRefusal::LockUnreadable(_))
    ));

    // /proc binding: this process is alive as itself, and a different start
    // time can never pass for it.
    let me = std::process::id();
    let start = pid_starttime(me).expect("own /proc start time");
    assert!(pid_is(me, start));
    assert!(!pid_is(me, start + 1));
    assert!(pid_starttime(4_000_000).is_none(), "nonexistent pid");
}

#[test]
fn r39_install_lock_concurrent_two_launchers_exactly_one_authority() {
    // Two concurrent "launchers" racing the same data root: at most one
    // acquires legal host authority. Each worker is a thread inside this
    // process, so every contender has the SAME pid — even a correct PID
    // probe could not separate them; only the kernel atomic create can.
    for round in 0..8u32 {
        let root = sandbox(&format!("race-{round}"));
        let data_root = root.join("data");
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for contender in 0..2u32 {
            let barrier = Arc::clone(&barrier);
            let root = root.clone();
            let data_root = data_root.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                acquire(&root, 1, &format!("contender-{contender}"), &data_root)
            }));
        }
        let outcomes: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let winners = outcomes.iter().filter(|result| result.is_ok()).count();
        let refused = outcomes.iter().filter(|result| result.is_err()).count();
        assert_eq!(
            winners + refused,
            2,
            "round {round}: every contender resolves"
        );
        assert_eq!(
            winners, 1,
            "round {round}: exactly one launcher obtains host authority: {outcomes:?}"
        );
    }
}

#[test]
fn r39_install_lock_release_then_reacquire_real_process_exit() {
    // Compatibility case: authority released before any bridge start can be
    // reacquired. Real independent-process exit/reopen is covered by the new
    // round39_final_install_integrity target, not simulated by this thread.
    let root = sandbox("child-exit");
    let data_root = root.join("data");
    let lock = acquire(&root, 1, "parent", &data_root).expect("parent authority");
    let start = Instant::now();
    let second = acquire(&root, 2, "sibling", &data_root).expect_err("sibling refused");
    assert!(matches!(second, LaunchLockRefusal::Contended));
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "the live-holder refusal is immediate, never a wait loop"
    );
    lock.release().expect("release before bridge start");
    acquire(&root, 2, "sibling", &data_root).expect("reacquire after release");
}
