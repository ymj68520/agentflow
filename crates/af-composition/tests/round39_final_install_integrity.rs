//! Round39 final-fix direct counterexamples for stable stale-lock recovery,
//! host initialization authority and real installed-launcher reopen.
//! No forced crash, process kill, Provider request or MCP operation is used.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use af_composition::durable_codec::encode_lower_hex;
use af_composition::install_lock::{
    LaunchLockRefusal, acquire, acquire_authority_with_test_barrier, pid_starttime,
};
use af_durability::journal::internal_sha2;
use serde_json::{Value, json};

fn sandbox(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/r39-final-install-integrity")
        .join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("sandbox created");
    root
}

fn seed_stale(root: &Path, phase: &str, bridge_pid: Value, bridge_start: Value) {
    std::fs::create_dir_all(root).expect("stale root");
    std::fs::write(
        root.join("host.lock"),
        json!({
            "schema": "agentflow.host-launch-lock.v2",
            "label": "af-launch",
            "phase": phase,
            "owner_id": "00000000000000000000000000000000",
            "generation": 7,
            "data_root": "/tmp/r39-final-stale",
            "launcher_pid": 4_000_000,
            "launcher_starttime": 1,
            "bridge_pid": bridge_pid,
            "bridge_starttime": bridge_start,
            "started_at_ms": 1
        })
        .to_string(),
    )
    .expect("stale record");
}

#[test]
fn stale_recovery_single_winner_and_fail_closed_identities() {
    let root = sandbox("stale-race");
    seed_stale(&root, "supervising", json!(4_000_001), json!(1));
    let path = root.join("host.lock");
    let original_inode = std::fs::metadata(&path).expect("stale metadata").ino();
    let original_bytes = std::fs::read(&path).expect("stale bytes");
    let barrier = Arc::new(Barrier::new(2));
    let mut threads = Vec::new();
    for contender in 0..2 {
        let root = root.clone();
        let barrier = Arc::clone(&barrier);
        let original_bytes = original_bytes.clone();
        threads.push(std::thread::spawn(move || {
            // Both contenders observe the SAME stale bytes before the internal
            // deterministic barrier releases either kernel-lock attempt.
            assert_eq!(
                std::fs::read(root.join("host.lock")).unwrap(),
                original_bytes
            );
            let outcome =
                acquire_authority_with_test_barrier(&root, &barrier).and_then(|mut lock| {
                    assert_eq!(lock.previous_generation(), 7);
                    lock.initialize(8, "af-launch", &root.join("data"))?;
                    Ok(lock)
                });
            (contender, outcome)
        }));
    }
    let outcomes: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().expect("contender joined"))
        .collect();
    let winners = outcomes.iter().filter(|(_, result)| result.is_ok()).count();
    assert_eq!(
        winners, 1,
        "at most one stale-lock recovery wins: {outcomes:?}"
    );
    assert!(
        outcomes
            .iter()
            .any(|(_, result)| matches!(result, Err(LaunchLockRefusal::Contended)))
    );
    assert_eq!(
        std::fs::metadata(&path).expect("current metadata").ino(),
        original_inode,
        "recovery never replaces the stable lock object"
    );
    let winner = outcomes
        .into_iter()
        .find_map(|(_, result)| result.ok())
        .expect("one current owner");
    assert_eq!(winner.record().expect("record")["generation"], 8);
    drop(winner);

    // Launcher disappearance during spawn/binding is NOT proof of child exit.
    let starting = sandbox("starting-unproven");
    seed_stale(&starting, "starting", Value::Null, Value::Null);
    assert!(matches!(
        acquire(&starting, 8, "af-launch", &starting.join("data")),
        Err(LaunchLockRefusal::UnprovenExit(_))
    ));

    // A dead launcher with a live, exactly bound bridge is still refused.
    let surviving = sandbox("surviving-bridge");
    let bridge_pid = std::process::id();
    seed_stale(
        &surviving,
        "supervising",
        json!(bridge_pid),
        json!(pid_starttime(bridge_pid).expect("own starttime")),
    );
    assert!(matches!(
        acquire(&surviving, 8, "af-launch", &surviving.join("data")),
        Err(LaunchLockRefusal::SurvivingBridge { pid }) if pid == bridge_pid
    ));

    // Missing fields and corrupt records never become recoverable stale locks.
    let missing = sandbox("missing-field");
    seed_stale(&missing, "supervising", json!(4_000_001), json!(1));
    let mut record: Value = serde_json::from_str(
        &std::fs::read_to_string(missing.join("host.lock")).expect("missing-field record"),
    )
    .expect("missing-field JSON");
    record.as_object_mut().unwrap().remove("launcher_starttime");
    std::fs::write(missing.join("host.lock"), record.to_string()).expect("write missing field");
    assert!(matches!(
        acquire(&missing, 8, "af-launch", &missing.join("data")),
        Err(LaunchLockRefusal::LockUnreadable(_))
    ));
    let corrupt = sandbox("corrupt");
    std::fs::write(corrupt.join("host.lock"), "{not-json").expect("corrupt record");
    assert!(matches!(
        acquire(&corrupt, 1, "af-launch", &corrupt.join("data")),
        Err(LaunchLockRefusal::LockUnreadable(_))
    ));
}

#[test]
fn stale_guard_cannot_rewrite_or_release_current_lock() {
    let root = sandbox("stale-guard");
    let data = root.join("data");
    let path = root.join("host.lock");
    let mut stale = acquire(&root, 1, "stale", &data).expect("first owner");
    stale.begin_bridge_start().expect("starting phase");

    // Controlled path replacement models a stale open file description. The
    // production implementation itself never performs this replacement.
    std::fs::rename(&path, root.join("host.lock.stale-observation")).expect("replace test path");
    let mut current = acquire(&root, 2, "current", &data).expect("new current object");
    let current_inode = std::fs::metadata(&path).expect("current inode").ino();
    let current_bytes = std::fs::read(&path).expect("current bytes");

    assert!(matches!(
        stale.bind_bridge(std::process::id()),
        Err(LaunchLockRefusal::NotOwner(_))
    ));
    assert!(matches!(
        stale.release(),
        Err(LaunchLockRefusal::NotOwner(_))
    ));
    assert_eq!(
        std::fs::read(&path).expect("unchanged current bytes"),
        current_bytes
    );
    assert_eq!(
        std::fs::metadata(&path).expect("unchanged inode").ino(),
        current_inode
    );
    assert_eq!(current.record().expect("current record")["generation"], 2);
    current
        .begin_bridge_start()
        .expect("stale operations cannot damage current ownership");
}

fn copy_resource(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination.parent().expect("resource parent")).expect("parent");
    std::fs::copy(source, destination).expect("resource copied");
}

fn collect_files(root: &Path, directory: &Path, files: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(directory).expect("resource directory") {
        let path = entry.expect("resource entry").path();
        let relative = path
            .strip_prefix(root)
            .expect("resource relative")
            .to_string_lossy()
            .replace('\\', "/");
        let metadata = std::fs::symlink_metadata(&path).expect("resource metadata");
        assert!(
            !metadata.file_type().is_symlink(),
            "test package has no symlinks"
        );
        if metadata.is_dir() {
            collect_files(root, &path, files);
        } else if metadata.is_file() && relative != "agentflow-package.json" {
            files.insert(relative);
        }
    }
}

fn refresh_manifest(install: &Path) {
    let mut paths = BTreeSet::new();
    collect_files(install, install, &mut paths);
    let resources: Vec<_> = paths
        .into_iter()
        .map(|path| {
            let bytes = std::fs::read(install.join(&path)).expect("manifest resource");
            json!({"path": path, "sha256": encode_lower_hex(&internal_sha2(&bytes)), "bytes": bytes.len()})
        })
        .collect();
    let manifest = json!({
        "package": "agentflow-local-experimental",
        "package_version": "0.39.0-experimental.2-final-fix.1",
        "round": 39,
        "platform": "linux-x64",
        "build_profile": "test-real-launcher",
        "resources": resources,
    });
    std::fs::write(
        install.join("agentflow-package.json"),
        serde_json::to_string_pretty(&manifest).unwrap() + "\n",
    )
    .expect("manifest written");
}

fn prepare_real_package(root: &Path) -> (PathBuf, PathBuf, u16) {
    let install = root.join("install");
    let home = root.join("home");
    let binaries = install.join("bin");
    std::fs::create_dir_all(&binaries).expect("binary directory");
    for name in ["af-launch", "af-bridge"] {
        let source = match name {
            "af-launch" => env!("CARGO_BIN_EXE_af-launch"),
            "af-bridge" => env!("CARGO_BIN_EXE_af-bridge"),
            _ => unreachable!(),
        };
        let destination = binaries.join(name);
        copy_resource(Path::new(source), &destination);
        let mut permissions = std::fs::metadata(&destination)
            .expect("binary metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&destination, permissions).expect("binary executable");
    }
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    copy_resource(
        &repository.join("crates/af-composition/editor/index.html"),
        &install.join("editor/index.html"),
    );
    // SessionManager::load reads these frozen inputs before accepting requests.
    // Ship the same exact set as the real package builder; this test never
    // falls back to reading the development workspace through the installed bridge.
    for module in [
        "core/machine-primitives.afidl",
        "specification-registry.afidl",
        "semantic-core.afidl",
        "semantic-ir.afidl",
        "effect-signature.afidl",
        "failure-row.afidl",
        "resource-requirement.afidl",
        "information-flow.afidl",
        "usage-signature.afidl",
        "cost-projection.afidl",
        "recovery-contract.afidl",
        "execution-requirements.afidl",
        "component-contract.afidl",
        "effect-resource-compatibility.afidl",
        "recovery-usage-coverage.afidl",
        "flow-execution-relation.afidl",
    ] {
        copy_resource(
            &repository.join("spec/idl").join(module),
            &install.join("runtime/spec/idl").join(module),
        );
    }
    copy_resource(
        &repository.join("spec/conformance/semantic-core/schema-universe.afidl"),
        &install.join("runtime/spec/conformance/semantic-core/schema-universe.afidl"),
    );
    for grant in [
        "round32-execution-takeover-grant.md",
        "round34-durable-collaboration-grant.md",
        "round39-live-persistent-grant.md",
    ] {
        copy_resource(
            &repository.join("engineering/policies").join(grant),
            &install.join("runtime/engineering/policies").join(grant),
        );
    }
    let port = TcpListener::bind(("127.0.0.1", 0))
        .expect("free loopback port")
        .local_addr()
        .expect("loopback address")
        .port();
    let config = json!({
        "schema": "agentflow.user-config.experimental",
        "port": port,
        "language": "zh-CN"
    });
    let config_text = serde_json::to_string_pretty(&config).unwrap() + "\n";
    std::fs::create_dir_all(install.join("config")).expect("install config directory");
    std::fs::write(install.join("config/agentflow.config.json"), &config_text)
        .expect("install config");
    let user_config = home.join(".local/share/agentflow/config/agentflow.config.json");
    std::fs::create_dir_all(user_config.parent().unwrap()).expect("user config directory");
    std::fs::write(user_config, config_text).expect("user config");
    refresh_manifest(&install);
    (install, home, port)
}

fn spawn_launcher(install: &Path, home: &Path, log: &Path) -> Child {
    let output = File::create(log).expect("launcher log");
    let errors = output.try_clone().expect("launcher error log");
    Command::new(install.join("bin/af-launch"))
        .current_dir(install)
        .env_clear()
        .env("HOME", home)
        .stdin(Stdio::null())
        .stdout(Stdio::from(output))
        .stderr(Stdio::from(errors))
        .spawn()
        .expect("real af-launch spawned")
}

fn access_token(log: &Path) -> Option<String> {
    let text = std::fs::read_to_string(log).ok()?;
    let tail = text.split("access_token=").nth(1)?;
    let token = tail.split_whitespace().next()?.to_owned();
    (token.len() == 64 && token.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(token)
}

fn shutdown(port: u16, token: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stream = loop {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(stream) => break stream,
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                assert!(
                    Instant::now() < deadline,
                    "shutdown connection refused: {error}"
                );
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("shutdown connection failed: {error}"),
        }
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    let request = format!(
        "POST /api/shutdown HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Session-Token: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .expect("shutdown request");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("shutdown response");
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "offline shutdown accepted"
    );
}

fn wait_token(child: &mut Child, log: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(token) = access_token(log) {
            return token;
        }
        if let Some(status) = child.try_wait().expect("launcher status") {
            panic!("launcher exited before token with {status}");
        }
        assert!(Instant::now() < deadline, "launcher readiness timed out");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn wait_exit(child: &mut Child) -> ExitStatus {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().expect("child status") {
            return status;
        }
        assert!(Instant::now() < deadline, "normal child exit timed out");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn real_launcher_first_init_race_normal_exit_and_reopen() {
    let root = sandbox("real-launcher");
    let (install, home, port) = prepare_real_package(&root);
    let logs = [root.join("race-a.log"), root.join("race-b.log")];
    let mut children = [
        spawn_launcher(&install, &home, &logs[0]),
        spawn_launcher(&install, &home, &logs[1]),
    ];

    let deadline = Instant::now() + Duration::from_secs(45);
    let (winner, loser_status) = loop {
        let tokens = [access_token(&logs[0]), access_token(&logs[1])];
        if tokens.iter().all(Option::is_some) {
            for (index, _child) in children.iter_mut().enumerate() {
                shutdown(port, tokens[index].as_deref().unwrap());
            }
            for child in &mut children {
                let _ = wait_exit(child);
            }
            panic!("two real launchers acquired host authority simultaneously");
        }
        let statuses = [
            children[0].try_wait().expect("first race status"),
            children[1].try_wait().expect("second race status"),
        ];
        if let (Some(status), Some(_)) = (statuses[0], &tokens[1]) {
            break (1, status);
        }
        if let (Some(status), Some(_)) = (statuses[1], &tokens[0]) {
            break (0, status);
        }
        if statuses.iter().all(Option::is_some) {
            panic!("both real launchers exited before a supervised bridge was ready");
        }
        if Instant::now() >= deadline {
            for (index, child) in children.iter_mut().enumerate() {
                if let Some(token) = &tokens[index] {
                    shutdown(port, token);
                    let _ = wait_exit(child);
                }
            }
            panic!("real launcher race did not resolve");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let loser = 1 - winner;
    assert_eq!(loser_status.code(), Some(2), "duplicate launch refused");
    let loser_log = std::fs::read_to_string(&logs[loser]).expect("loser log");
    assert!(
        loser_log.contains("duplicate_start_refused"),
        "refusal is at host authority"
    );

    let token = access_token(&logs[winner]).expect("winner token");
    shutdown(port, &token);
    let winner_status = wait_exit(&mut children[winner]);
    assert!(
        winner_status.success(),
        "winner exits normally after offline shutdown"
    );
    let winner_log = std::fs::read_to_string(&logs[winner]).expect("winner log");
    assert!(winner_log.contains("single_host_lock_acquired generation=1"));
    assert!(winner_log.contains("host_exit_verified generation=1"));

    let data = home.join(".local/share/agentflow");
    let host = data.join("host");
    let key = std::fs::read_to_string(host.join("supervision.key")).expect("one supervision key");
    assert_eq!(key.trim().len(), 64);
    let state: Value = serde_json::from_str(
        &std::fs::read_to_string(host.join("host-state.json")).expect("generation 1 state"),
    )
    .expect("state JSON");
    assert_eq!(state["generation"], 1);
    let lock: Value = serde_json::from_str(
        &std::fs::read_to_string(host.join("host.lock")).expect("stable released lock"),
    )
    .expect("lock JSON");
    assert_eq!(lock["schema"], "agentflow.host-launch-lock.v2");
    assert_eq!(lock["generation"], 1);
    assert_eq!(lock["phase"], "released");
    let receipts = std::fs::read_dir(host.join("exit-receipts"))
        .expect("exit receipts")
        .count();
    assert_eq!(
        receipts, 1,
        "the losing first initializer issued no receipt"
    );

    // A normal independent process exit permits exactly one legal reopen,
    // retains the same key and allocates exactly the next generation.
    let reopen_log = root.join("reopen.log");
    let mut reopen = spawn_launcher(&install, &home, &reopen_log);
    let reopen_token = wait_token(&mut reopen, &reopen_log);
    shutdown(port, &reopen_token);
    assert!(
        wait_exit(&mut reopen).success(),
        "reopened host exits normally"
    );
    let reopen_text = std::fs::read_to_string(&reopen_log).expect("reopen log text");
    assert!(reopen_text.contains("previous_host_exit_verified generation=1"));
    assert!(reopen_text.contains("single_host_lock_acquired generation=2"));
    assert_eq!(
        std::fs::read_to_string(host.join("supervision.key")).expect("unchanged key"),
        key
    );
    let reopened: Value = serde_json::from_str(
        &std::fs::read_to_string(host.join("host-state.json")).expect("generation 2 state"),
    )
    .expect("reopened state JSON");
    assert_eq!(reopened["generation"], 2);
    assert!(host.join("exit-receipts/generation-2.json").is_file());
}
