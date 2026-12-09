//! The Round38 user launcher: the one normal-user entry point of the local
//! experimental AgentFlow package.
//!
//! # Role and safeguards (Owner-approved minimal scope, 2026-12-04)
//!
//! * foreground only: the user starts `af-launch`, it supervises exactly the
//!   one `af-bridge` child it spawned itself, and everything ends when the
//!   user closes it — no daemon, no autostart, no restart-on-failure;
//! * installed-package mode only: without `agentflow-package.json` beside the
//!   executable (or its parent) it refuses to run, so development never
//!   accidentally routes through the user data root;
//! * validates the package manifest digests, the user configuration and the
//!   fixed data directories BEFORE any child starts;
//! * the data root is the single fixed user directory
//!   `$HOME/.local/share/agentflow` — install directory and user data are
//!   strictly separated, and a copied install cannot duplicate Grant state
//!   (the store identity binds the one approved root);
//! * single instance: a stable kernel-flocked lock with PID/starttime identity
//!   refuses duplicate starts and never recovers by delete-plus-recreate;
//! * spawns only the package's own `bin/af-bridge` with fixed arguments —
//!   no shell, no user input interpretation, no arbitrary programs;
//! * binds loopback only (enforced by the bridge itself) and generates a
//!   fresh access token from `/dev/urandom` on every launch;
//! * after a real `Child::wait` zero exit it records a signed exit receipt;
//!   a previous generation without a valid receipt is reported honestly and
//!   takeover of unfinished work stays refused by the durable machinery —
//!   an exit receipt is never fabricated;
//! * failures propagate the real child exit code; nothing is ever restarted
//!   or retried in the background.

use af_durability::journal::internal_sha2;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

const HOST_STATE_SCHEMA: &str = "agentflow.r38.host-state.experimental";
const EXIT_RECEIPT_SCHEMA: &str = "agentflow.r38.host-exit-receipt.experimental";
const HOST_DIR: &str = "host";
const EXIT_RECEIPT_DIR: &str = "exit-receipts";
const SUPERVISION_KEY_LEAF: &str = "supervision.key";
const HOST_STATE_LEAF: &str = "host-state.json";
const CONFIG_LEAF: &str = "agentflow.config.json";
const CONFIG_KEYS: [&str; 3] = ["schema", "port", "language"];

fn fail(code: &str, detail: &str) -> ! {
    eprintln!("launch_failed: {code}: {detail}");
    std::process::exit(2);
}

fn warn(code: &str, detail: &str) {
    eprintln!("launch_warning: {code}: {detail}");
}

fn sha256_hex(payload: &[u8]) -> String {
    af_composition::durable_codec::encode_lower_hex(&internal_sha2(payload))
}

fn read_json(path: &Path, code: &str) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
    serde_json::from_str(&text).unwrap_or_else(|error| {
        fail(
            code,
            &format!("{} is not valid JSON: {error}", path.display()),
        )
    })
}

fn validate_resource_path(relative: &str) {
    let legal = !relative.is_empty()
        && relative != "agentflow-package.json"
        && !relative.starts_with('/')
        && !relative.contains('\\')
        && relative
            .split('/')
            .all(|component| !component.is_empty() && component != "." && component != "..")
        && Path::new(relative)
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)));
    if !legal {
        fail(
            "package_manifest_invalid",
            &format!("illegal or non-relative resource path: {relative:?}"),
        );
    }
}

fn collect_actual_resources(
    install_root: &Path,
    directory: &Path,
    actual: &mut std::collections::BTreeSet<String>,
) {
    for entry in std::fs::read_dir(directory)
        .unwrap_or_else(|error| fail("package_resource_missing", &error.to_string()))
    {
        let path = entry
            .unwrap_or_else(|error| fail("package_resource_missing", &error.to_string()))
            .path();
        let metadata = std::fs::symlink_metadata(&path).unwrap_or_else(|error| {
            fail(
                "package_resource_missing",
                &format!("{}: {error}", path.display()),
            )
        });
        if metadata.file_type().is_symlink() {
            fail(
                "package_resource_missing",
                &format!(
                    "{}: symbolic links are not package resources",
                    path.display()
                ),
            );
        }
        if metadata.is_dir() {
            collect_actual_resources(install_root, &path, actual);
            continue;
        }
        if !metadata.is_file() {
            fail(
                "package_resource_missing",
                &format!("{}: not a regular file", path.display()),
            );
        }
        let relative = path
            .strip_prefix(install_root)
            .unwrap_or_else(|_| fail("package_manifest_invalid", "resource escaped install root"))
            .to_string_lossy()
            .replace('\\', "/");
        if relative != "agentflow-package.json" {
            actual.insert(relative);
        }
    }
}

fn write_private(path: &Path, payload: &str, code: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", parent.display())));
    }
    let staging = path.with_extension("staging");
    {
        let mut file = std::fs::File::create(&staging)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", staging.display())));
        file.write_all(payload.as_bytes())
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", staging.display())));
        set_private_permissions(&staging, code);
    }
    std::fs::rename(&staging, path)
        .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
}

fn set_private_permissions(path: &Path, code: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
        let mut permissions = meta.permissions();
        permissions.set_mode(0o600);
        std::fs::set_permissions(path, permissions)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, code);
    }
}

fn make_private_dir(path: &Path, code: &str) {
    std::fs::create_dir_all(path)
        .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(path)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
        let mut permissions = meta.permissions();
        permissions.set_mode(0o700);
        let _ = std::fs::set_permissions(path, permissions);
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        let _ = code;
    }
}

fn now_unix_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

fn random_hex(bytes: usize, code: &str) -> String {
    let mut payload = vec![0u8; bytes];
    std::fs::File::open("/dev/urandom")
        .unwrap_or_else(|error| fail(code, &format!("/dev/urandom: {error}")))
        .read_exact(&mut payload)
        .unwrap_or_else(|error| fail(code, &format!("/dev/urandom read: {error}")));
    af_composition::durable_codec::encode_lower_hex(&payload)
}

/// The supervision secret binds exit receipts to THIS data directory. It is
/// a lifecycle-evidence key only — it never authorizes business execution
/// and is independent of the store authority secret.
fn supervision_key(host_dir: &Path) -> String {
    let path = host_dir.join(SUPERVISION_KEY_LEAF);
    if path.is_file() {
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| fail("host_supervision_key_unreadable", &format!("{error}")));
        let trimmed = text.trim();
        if trimmed.len() == 64 && trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return trimmed.to_owned();
        }
        fail(
            "host_supervision_key_invalid",
            "the supervision key must be 64 hex characters",
        );
    }
    let key = random_hex(32, "host_supervision_key_unavailable");
    write_private(&path, &key, "host_supervision_key_unavailable");
    key
}

fn receipt_signature(key_hex: &str, fields: &[&str]) -> String {
    let payload = format!(
        "agentflow.r38.exit-receipt\x1f{key_hex}\x1f{}",
        fields.join("\x1f")
    );
    sha256_hex(payload.as_bytes())
}

fn exit_receipt_path(host_dir: &Path, generation: u64) -> PathBuf {
    host_dir
        .join(EXIT_RECEIPT_DIR)
        .join(format!("generation-{generation}.json"))
}

fn verify_previous_exit(host_dir: &Path, key_hex: &str, previous: &Value) -> bool {
    let Some(generation) = previous["generation"].as_u64() else {
        return false;
    };
    let path = exit_receipt_path(host_dir, generation);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    if value["schema"] != json!(EXIT_RECEIPT_SCHEMA)
        || value["generation"] != previous["generation"]
        || value["pid"] != previous["pid"]
        || value["exit_code"] != json!(0)
        || value["data_root"] != previous["data_root"]
    {
        return false;
    }
    let fields = [
        value["generation"]
            .as_u64()
            .map(|v| v.to_string())
            .unwrap_or_default(),
        value["pid"]
            .as_u64()
            .map(|v| v.to_string())
            .unwrap_or_default(),
        value["exit_code"]
            .as_i64()
            .map(|v| v.to_string())
            .unwrap_or_default(),
        value["data_root"].as_str().unwrap_or_default().to_owned(),
        value["observation"].as_str().unwrap_or_default().to_owned(),
    ];
    let field_refs: Vec<&str> = fields.iter().map(String::as_str).collect();
    let expected = receipt_signature(key_hex, &field_refs);
    value["signature"] == json!(expected)
}

fn validate_config(value: &Value) -> (u16, String) {
    let object = value
        .as_object()
        .unwrap_or_else(|| fail("config_invalid", "the configuration must be a JSON object"));
    let keys: std::collections::BTreeSet<&str> = object.keys().map(String::as_str).collect();
    let expected: std::collections::BTreeSet<&str> = CONFIG_KEYS.into_iter().collect();
    if keys != expected {
        fail(
            "config_invalid",
            &format!(
                "expected exactly the fields {CONFIG_KEYS:?}, found {keys:?}; unknown or missing fields are refused"
            ),
        );
    }
    if value["schema"] != json!("agentflow.user-config.experimental") {
        fail(
            "config_invalid",
            "schema must be agentflow.user-config.experimental",
        );
    }
    let port = value["port"].as_u64().unwrap_or_else(|| {
        fail(
            "config_invalid",
            "port must be an integer between 1 and 65535",
        )
    });
    let port = u16::try_from(port)
        .ok()
        .filter(|port| *port > 0)
        .unwrap_or_else(|| {
            fail(
                "config_invalid",
                "port must be an integer between 1 and 65535",
            )
        });
    let language = value["language"]
        .as_str()
        .unwrap_or_else(|| fail("config_invalid", "language must be a string"));
    (port, language.to_owned())
}

fn main() -> ExitCode {
    // Installed-package mode only: this launcher never runs from a dev tree.
    if !af_composition::durable_takeover::installed_package_mode() {
        fail(
            "not_installed_package",
            "agentflow-package.json was not found beside af-launch; start AgentFlow from an installed package directory",
        );
    }
    let install_root = match af_composition::durable_takeover::installed_package_root() {
        Ok(root) => root,
        Err(error) => fail("package_root_unavailable", &error.to_string()),
    };
    let manifest = read_json(
        &install_root.join(af_composition::durable_takeover::PACKAGE_MANIFEST_LEAF),
        "package_manifest_unreadable",
    );
    let package_version = manifest["package_version"]
        .as_str()
        .unwrap_or_else(|| fail("package_manifest_invalid", "package_version is missing"));

    // Verify the delivered runtime resources before anything starts.
    let resources = manifest["resources"]
        .as_array()
        .unwrap_or_else(|| fail("package_manifest_invalid", "resources inventory is missing"));
    let mut declared = std::collections::BTreeSet::new();
    for resource in resources {
        let relative = resource["path"]
            .as_str()
            .unwrap_or_else(|| fail("package_manifest_invalid", "a resource entry has no path"));
        validate_resource_path(relative);
        if !declared.insert(relative.to_owned()) {
            fail(
                "package_manifest_invalid",
                &format!("{relative}: duplicate resource path"),
            );
        }
        let expected_digest = resource["sha256"].as_str().unwrap_or_else(|| {
            fail(
                "package_manifest_invalid",
                &format!("{relative}: no sha256"),
            )
        });
        let expected_bytes = resource["bytes"].as_u64().unwrap_or_else(|| {
            fail(
                "package_manifest_invalid",
                &format!("{relative}: no byte length"),
            )
        });
        let path = install_root.join(relative);
        let bytes = std::fs::read(&path).unwrap_or_else(|error| {
            fail("package_resource_missing", &format!("{relative}: {error}"))
        });
        if bytes.len() as u64 != expected_bytes {
            fail(
                "package_resource_length_mismatch",
                &format!(
                    "{relative}: manifest {expected_bytes} != actual {}",
                    bytes.len()
                ),
            );
        }
        let actual = sha256_hex(&bytes);
        if actual != expected_digest {
            fail(
                "package_resource_digest_mismatch",
                &format!("{relative}: manifest {expected_digest} != actual {actual}"),
            );
        }
    }
    let mut actual = std::collections::BTreeSet::new();
    collect_actual_resources(&install_root, &install_root, &mut actual);
    if declared != actual {
        fail(
            "package_resource_set_mismatch",
            &format!(
                "declared resources differ from actual files; missing={:?}, extra={:?}",
                declared.difference(&actual).collect::<Vec<_>>(),
                actual.difference(&declared).collect::<Vec<_>>()
            ),
        );
    }
    println!(
        "package_verified=true version={package_version} resources={}",
        declared.len()
    );

    // The fixed user data root (Owner-approved Round38 migration contract).
    let data_root = match af_composition::durable_takeover::user_data_root_path() {
        Ok(root) => root,
        Err(error) => fail("user_data_root_unavailable", &error.to_string()),
    };
    for dir in [
        "approved", "projects", "config", "logs", "backups", HOST_DIR,
    ] {
        make_private_dir(&data_root.join(dir), "user_data_root_unusable");
    }
    println!("data_root={}", data_root.display());

    // Configuration: first use copies the delivered template; an existing
    // user configuration is never overwritten by an upgrade.
    let config_path = data_root.join("config").join(CONFIG_LEAF);
    if !config_path.is_file() {
        let template_path = install_root.join("config").join(CONFIG_LEAF);
        let template = std::fs::read_to_string(&template_path).unwrap_or_else(|error| {
            fail(
                "config_template_missing",
                &format!("{}: {error}", template_path.display()),
            )
        });
        write_private(&config_path, &template, "config_write_failed");
        println!("first_run_config_created={}", config_path.display());
    }
    let config = read_json(&config_path, "config_unreadable");
    let (port, language) = validate_config(&config);
    println!("config_ok port={port} language={language}");

    // One authority boundary covers the stable kernel lock, supervision-key
    // initialization, previous-state observation, generation allocation,
    // bridge identity binding and eventual exit-receipt issuance. No contender
    // can delete/recreate this lock while another launcher owns it.
    let host_dir = data_root.join(HOST_DIR);
    let state_path = host_dir.join(HOST_STATE_LEAF);
    let mut host_lock = match af_composition::install_lock::acquire_authority(&host_dir) {
        Ok(lock) => lock,
        Err(af_composition::install_lock::LaunchLockRefusal::ActiveHolder {
            pid,
            generation: holder_generation,
            ..
        }) => {
            eprintln!(
                "duplicate_start_refused: previous AgentFlow host (pid {pid}, generation {holder_generation}) is still running; close it first (Studio 页面右上角“关闭宿主”，或结束该进程)"
            );
            return ExitCode::from(2);
        }
        Err(af_composition::install_lock::LaunchLockRefusal::SurvivingBridge { pid }) => {
            eprintln!(
                "duplicate_start_refused: the supervised bridge (pid {pid}) of a previous host is still running; close it first"
            );
            return ExitCode::from(2);
        }
        Err(af_composition::install_lock::LaunchLockRefusal::Contended) => {
            eprintln!(
                "duplicate_start_refused: another AgentFlow launcher currently holds the host authority"
            );
            return ExitCode::from(2);
        }
        Err(other) => fail(
            "single_host_lock_refused",
            &format!("the single-host authority could not be established safely: {other:?}"),
        ),
    };

    // These operations deliberately happen AFTER acquiring host_lock and
    // before spawning anything. A concurrent first launch therefore cannot
    // mint a different key or allocate the same generation.
    let key_hex = supervision_key(&host_dir);
    let mut previous_state_generation = 0u64;
    if state_path.is_file() {
        let previous = read_json(&state_path, "host_state_unreadable");
        if previous["schema"] != json!(HOST_STATE_SCHEMA)
            || previous["version"] != json!(1)
            || previous["data_root"] != json!(data_root.to_string_lossy())
        {
            fail(
                "host_state_invalid",
                "schema/version/data_root are missing or do not match this user data root",
            );
        }
        let previous_pid = previous["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid > 0)
            .unwrap_or_else(|| fail("host_state_invalid", "pid is missing or invalid"));
        let previous_start = previous["pid_starttime"]
            .as_u64()
            .filter(|start| *start > 0)
            .unwrap_or_else(|| fail("host_state_invalid", "pid_starttime is missing or invalid"));
        previous_state_generation = previous["generation"]
            .as_u64()
            .filter(|generation| *generation > 0)
            .unwrap_or_else(|| fail("host_state_invalid", "generation is missing or invalid"));
        if previous["started_at_ms"].as_u64().is_none() {
            fail("host_state_invalid", "started_at_ms is missing");
        }
        match af_composition::install_lock::require_bridge_exited(previous_pid, previous_start) {
            Ok(()) => {}
            Err(af_composition::install_lock::LaunchLockRefusal::SurvivingBridge { pid }) => {
                eprintln!(
                    "duplicate_start_refused: the bridge (pid {pid}) recorded in host state is still running"
                );
                return ExitCode::from(2);
            }
            Err(other) => fail(
                "previous_host_exit_unproven",
                &format!("the previous bridge identity cannot be resolved safely: {other:?}"),
            ),
        }
        if verify_previous_exit(&host_dir, &key_hex, &previous) {
            println!(
                "previous_host_exit_verified generation={previous_state_generation} pid={previous_pid} exit_code=0"
            );
        } else {
            warn(
                "previous_host_exit_receipt_missing",
                &format!(
                    "generation {previous_state_generation} (pid {previous_pid}) has no valid zero-exit receipt; completed data stays readable, unfinished work requires the legal controlled takeover and is never auto-retried"
                ),
            );
        }
    }
    let previous_lock_generation = host_lock.previous_generation();
    if previous_lock_generation > 0
        && previous_state_generation > 0
        && previous_lock_generation != previous_state_generation
    {
        fail(
            "host_generation_conflict",
            &format!(
                "lock generation {previous_lock_generation} differs from host-state generation {previous_state_generation}"
            ),
        );
    }
    let previous_generation = previous_lock_generation.max(previous_state_generation);
    let generation = previous_generation.checked_add(1).unwrap_or_else(|| {
        fail(
            "host_generation_conflict",
            "the next host generation is not representable",
        )
    });
    host_lock
        .initialize(generation, "af-launch", &data_root)
        .unwrap_or_else(|error| {
            fail(
                "single_host_lock_refused",
                &format!("host initialization could not be published safely: {error:?}"),
            )
        });
    println!("single_host_lock_acquired generation={generation}");

    // Fresh loopback access token for this launch (never written to logs).
    let token = random_hex(32, "token_unavailable");

    // Spawn exactly the package's own bridge — fixed program, fixed argument
    // set, no shell, no user input interpretation.
    let bridge = install_root.join("bin").join("af-bridge");
    if !bridge.is_file() {
        fail(
            "bridge_missing",
            &format!("{} is not a file", bridge.display()),
        );
    }
    // Persist the spawn window BEFORE spawning. If this launcher disappears
    // before bind_bridge, the next launch fails closed instead of assuming
    // that an unrecorded child must have exited.
    host_lock.begin_bridge_start().unwrap_or_else(|error| {
        fail(
            "single_host_lock_refused",
            &format!("the bridge spawn window could not be recorded: {error:?}"),
        )
    });
    let mut child = Command::new(&bridge)
        .arg("--studio")
        .arg("--port")
        .arg(port.to_string())
        .arg("--token")
        .arg(&token)
        .arg("--projects")
        .arg(data_root.join("projects"))
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|error| fail("bridge_spawn_failed", &format!("{error}")));
    let bridge_pid = child.id();
    // Bind the supervised bridge into the held lock so a future stale
    // recovery can prove a surviving bridge, then record the real child PID
    // (with its /proc start time, defeating PID recycling) for the
    // duplicate-start check of the NEXT launch.
    host_lock.bind_bridge(bridge_pid).unwrap_or_else(|error| {
        fail(
            "single_host_lock_refused",
            &format!("the held lock could not record the supervised bridge: {error:?}"),
        )
    });
    write_private(
        &state_path,
        &json!({
            "schema": HOST_STATE_SCHEMA,
            "version": 1,
            "generation": generation,
            "pid": bridge_pid,
            "pid_starttime": af_composition::install_lock::pid_starttime(bridge_pid).unwrap_or(0),
            "started_at_ms": now_unix_ms(),
            "data_root": data_root.to_string_lossy(),
        })
        .to_string(),
        "host_state_write_failed",
    );
    println!(
        "studio_url=http://127.0.0.1:{port}/ access_token={token} (把访问令牌粘贴到页面“设置”中的令牌输入框)"
    );
    println!("stop_hint=在 Studio 页面点击“关闭宿主”，或在终端按 Ctrl+C");

    // Foreground supervision: exactly one real Child::wait.
    let status = child
        .wait()
        .unwrap_or_else(|error| fail("bridge_wait_failed", &format!("{error}")));
    let exit_code = status.code().unwrap_or(-1);
    if exit_code == 0 {
        // The bridge really exited 0 under this supervisor's Child::wait.
        // Round38 §六: mint the store exit receipts now — the run receipts
        // from the disk scan (PID-bound) and the collaboration receipts from
        // the bridge's shutdown manifest, each re-verified against the disk
        // store before recording. A failure here is honest and non-fatal for
        // the launcher: the restore gates stay fail-closed instead.
        if let Ok(authority) =
            af_composition::durable_takeover::R32HostAuthority::open_active_host_root()
        {
            let run_root = data_root.join("approved").join("runs");
            match authority.record_run_exit_receipts_from_supervised_exit(&run_root, bridge_pid, 0)
            {
                Ok(run_ids) => println!("supervised_run_receipts={}", run_ids.len()),
                Err(error) => warn("run_receipt_recording_failed", &error.to_string()),
            }
            let manifest_path = host_dir.join("shutdown-manifest.json");
            if manifest_path.is_file() {
                match std::fs::read_to_string(&manifest_path)
                    .map_err(|error| error.to_string())
                    .and_then(|text| {
                        serde_json::from_str::<Value>(&text).map_err(|error| error.to_string())
                    }) {
                    Ok(manifest) => {
                        let mut minted = 0usize;
                        let mut skipped = 0usize;
                        if let Some(facts) = manifest["facts"].as_array() {
                            for fact in facts {
                                let mint = (|| -> Result<(), String> {
                                    let outer = fact["outer_session"]
                                        .as_str()
                                        .ok_or("outer_session missing")?;
                                    let project =
                                        fact["project"].as_str().ok_or("project missing")?;
                                    let instance = fact["instance_id"]
                                        .as_str()
                                        .ok_or("instance_id missing")?;
                                    let store = af_composition::durable_collaboration::DurableCollaborationStore::open_existing(
                                        &authority, outer, project, instance,
                                    ).map_err(|error| error.to_string())?;
                                    let state = store.state();
                                    let owner =
                                        state.current_owner().ok_or("no committed owner")?;
                                    let release =
                                        state.current_release().ok_or("no committed release")?;
                                    if owner.process_id != bridge_pid {
                                        return Err("manifest PID does not match the reaped host"
                                            .to_owned());
                                    }
                                    if owner.digest()
                                        != fact["owner_fact_digest"].as_str().unwrap_or_default()
                                        || release.digest()
                                            != fact["previous_release_digest"]
                                                .as_str()
                                                .unwrap_or_default()
                                    {
                                        return Err("manifest digests do not match the disk store"
                                            .to_owned());
                                    }
                                    let exited = af_composition::durable_takeover::ObservedChildExit::from_reaped(bridge_pid, 0);
                                    authority
                                        .record_collab_exit_receipt_from_reaped(
                                            outer,
                                            project,
                                            instance,
                                            owner.owner_generation,
                                            &owner.owner_id,
                                            owner.process_id,
                                            &owner.digest(),
                                            &release.digest(),
                                            &exited,
                                        )
                                        .map_err(|error| error.to_string())?;
                                    Ok(())
                                })();
                                match mint {
                                    Ok(()) => minted += 1,
                                    Err(detail) => {
                                        skipped += 1;
                                        warn("collab_receipt_skipped", &detail);
                                    }
                                }
                            }
                        }
                        println!("supervised_collab_receipts minted={minted} skipped={skipped}");
                        // The manifest is consumed: keep it as evidence under
                        // a rotated name so it cannot re-mint receipts.
                        let _ = std::fs::rename(
                            &manifest_path,
                            host_dir
                                .join(format!("shutdown-manifest.consumed-gen-{generation}.json")),
                        );
                    }
                    Err(detail) => warn("shutdown_manifest_unreadable", &detail),
                }
            }
        } else {
            warn(
                "store_authority_unavailable",
                "the supervisor could not open the user store authority; restore gates stay fail-closed",
            );
        }
        let fields = [
            generation.to_string(),
            bridge_pid.to_string(),
            "0".to_owned(),
            data_root.to_string_lossy().into_owned(),
            "child_wait_zero_exit".to_owned(),
        ];
        let field_refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        let mut receipt = json!({
            "schema": EXIT_RECEIPT_SCHEMA,
            "version": 1,
            "generation": generation,
            "pid": bridge_pid,
            "exit_code": 0,
            "data_root": data_root.to_string_lossy(),
            "observation": "child_wait_zero_exit",
            "finished_at_ms": now_unix_ms(),
        });
        receipt["signature"] = json!(receipt_signature(&key_hex, &field_refs));
        write_private(
            &exit_receipt_path(&host_dir, generation),
            &receipt.to_string(),
            "exit_receipt_write_failed",
        );
        println!("host_exit_verified generation={generation} pid={bridge_pid} exit_code=0");
        // Receipt issuance and release remain under the same held authority.
        // The stable lock object is retained with a `released` record; it is
        // never removed or replaced during recovery.
        host_lock
            .mark_exit_receipt_issued()
            .unwrap_or_else(|error| {
                fail(
                    "single_host_lock_release_failed",
                    &format!(
                        "the issued exit receipt could not be bound to the host lock: {error:?}"
                    ),
                )
            });
        host_lock.release().unwrap_or_else(|error| {
            fail(
                "single_host_lock_release_failed",
                &format!("the current host authority could not be released safely: {error:?}"),
            )
        });
        ExitCode::SUCCESS
    } else {
        warn(
            "host_abnormal_exit",
            &format!(
                "pid {bridge_pid} exited with code {exit_code}; no exit receipt is issued and nothing is restarted"
            ),
        );
        // Abnormal exit has no zero-exit receipt. Dropping this guard releases
        // only the kernel flock; the supervising record remains, so recovery
        // re-proves the exact bridge exit and never fabricates a clean receipt.
        drop(host_lock);
        ExitCode::from(u8::try_from(exit_code).unwrap_or(1))
    }
}
