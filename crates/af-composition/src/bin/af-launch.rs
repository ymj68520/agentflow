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
//!   (`$HOME/.local/share/agentflow` on Linux, `%LOCALAPPDATA%\AgentFlow` on
//!   Windows) — install directory and user data are strictly separated, and a
//!   copied install cannot duplicate Grant state (the store identity binds the
//!   one approved root);
//! * single instance: a stable kernel-flocked lock with PID/starttime identity
//!   refuses duplicate starts and never recovers by delete-plus-recreate;
//! * spawns only the package's own `bin/af-bridge` (`af-bridge.exe` on Windows)
//!   with fixed arguments — no shell, no user input interpretation, no
//!   arbitrary programs;
//! * binds loopback only (enforced by the bridge itself) and generates a
//!   fresh access token from the platform entropy source on every launch;
//! * after a real `Child::wait` zero exit it records a signed exit receipt;
//!   a previous generation without a valid receipt is reported honestly and
//!   takeover of unfinished work stays refused by the durable machinery —
//!   an exit receipt is never fabricated;
//! * failures propagate the real child exit code; nothing is ever restarted
//!   or retried in the background.

use af_durability::journal::internal_sha2;
use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

// Progress reporting must never take the process down. `println!` panics when
// the write fails, and a supervisor that stops reading our stdout closes the
// pipe: on Windows that is ERROR_BROKEN_PIPE (os error 232), which killed the
// bridge right after `bridge_ready` and made every later connection fail. These
// macros keep the same output on a healthy console and simply drop a failed
// write otherwise, so logging can never become a lifecycle decision.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}
macro_rules! say_err {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

const HOST_STATE_SCHEMA: &str = "agentflow.r38.host-state.experimental";
const EXIT_RECEIPT_SCHEMA: &str = "agentflow.r38.host-exit-receipt.experimental";
const HOST_DIR: &str = "host";
const EXIT_RECEIPT_DIR: &str = "exit-receipts";
const SUPERVISION_KEY_LEAF: &str = "supervision.key";
const HOST_STATE_LEAF: &str = "host-state.json";
const CONFIG_LEAF: &str = "agentflow.config.json";
const CONFIG_KEYS: [&str; 3] = ["schema", "port", "language"];

fn fail(code: &str, detail: &str) -> ! {
    say_err!("launch_failed: {code}: {detail}");
    std::process::exit(2);
}

fn warn(code: &str, detail: &str) {
    say_err!("launch_warning: {code}: {detail}");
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

/// Upper bound on any host-private text payload this launcher writes.
const MAX_PRIVATE_PAYLOAD_BYTES: u64 = 1 << 20;

/// Publish `payload` at `path` with the platform private rule installed before the
/// first byte is written, then prove the published object still carries it.
///
/// N2-02 §4.4: the mechanism is the platform adapter, not a local `chmod` and not a
/// no-op. On POSIX it is `0600`; on Windows it is a protected DACL with the current
/// user, `S-1-5-18` and `S-1-5-32-544`.
fn write_private(path: &Path, payload: &str, code: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .unwrap_or_else(|error| fail(code, &format!("{}: {error}", parent.display())));
    }
    let staging = path.with_extension("staging");
    // The staging name belongs to this launcher and is never authoritative, so a
    // leftover from an interrupted run may be removed: it cannot destroy a fact the
    // product relies on.
    let _ = std::fs::remove_file(&staging);
    {
        let mut file = af_composition::platform::create_private_host_file(&staging)
            .unwrap_or_else(|detail| fail(code, &detail));
        file.write_all(payload.as_bytes())
            .unwrap_or_else(|error| fail(code, &error.to_string()));
        file.sync_all()
            .unwrap_or_else(|error| fail(code, &error.to_string()));
    }
    std::fs::rename(&staging, path)
        .unwrap_or_else(|error| fail(code, &format!("{}: {error}", path.display())));
    // A rename moves the object, so the file at `path` is the file whose rule was
    // verified. Re-proving it at the final name is what rules out a substitution
    // between the staging name and the destination.
    af_composition::platform::verify_private_host_file(path, MAX_PRIVATE_PAYLOAD_BYTES)
        .unwrap_or_else(|detail| fail(code, &detail));
}

/// Ensure a host directory carries the platform private rule.
///
/// `adopt_existing` is `true` on purpose: the path is derived from this product's
/// own fixed data-root layout, and the whole chain has already been accepted by the
/// resolution-based confinement check. Adoption of an existing directory is logged,
/// never silent, and never applied to a directory the product did not derive itself.
fn make_private_dir(path: &Path, code: &str) {
    let report = af_composition::platform::ensure_private_host_directory(path, true)
        .unwrap_or_else(|detail| fail(code, &detail));
    if report.hardened() {
        say!(
            "host_directory_hardened path={} rule={}",
            path.display(),
            report.summary()
        );
    }
}

/// Adopt private material that was written before the platform adapter existed.
///
/// Every path here is one this product created through its own fixed layout. Before
/// AR-02A — and before this round wired the adapter — those files were written with
/// nothing but the inherited profile rule, which the product cannot verify, and the
/// read-time check now refuses them. The choice is therefore: adopt deliberately and say
/// so, or refuse to start. Adoption is bounded to this closed list; it is not applied to
/// every file in the store, because one blanket rule is not the same contract as a rule
/// chosen per material class.
///
/// A file whose rule is already correct is left untouched, so an ordinary restart writes
/// nothing.
fn adopt_legacy_private_material(data_root: &Path) {
    let host_dir = data_root.join(HOST_DIR);
    let mut candidates = vec![
        host_dir.join(SUPERVISION_KEY_LEAF),
        host_dir.join(HOST_STATE_LEAF),
        data_root
            .join("approved")
            .join(af_composition::durable_takeover::R32_HOST_AUTHORITY_LEAF),
    ];
    if let Ok(entries) = std::fs::read_dir(host_dir.join(EXIT_RECEIPT_DIR)) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|extension| extension == "json") {
                candidates.push(path);
            }
        }
    }
    let mut adopted = 0_u32;
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        if af_composition::platform::verify_private_host_file(&path, MAX_PRIVATE_PAYLOAD_BYTES)
            .is_ok()
        {
            continue;
        }
        match af_composition::platform::harden_private_host_file(&path, MAX_PRIVATE_PAYLOAD_BYTES) {
            Ok(rule) => {
                adopted += 1;
                say!(
                    "legacy_private_material_adopted path={} rule={rule}",
                    path.display()
                );
            }
            Err(detail) => fail(
                "host_private_material_unadoptable",
                &format!("{}: {detail}", path.display()),
            ),
        }
    }
    if adopted > 0 {
        say!("legacy_private_material_adopted_count={adopted}");
    }
}

fn now_unix_ms() -> u128 {    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis())
}

fn random_hex(bytes: usize, code: &str) -> String {
    let mut payload = vec![0u8; bytes];
    af_composition::platform::random_bytes(&mut payload)
        .unwrap_or_else(|error| fail(code, &format!("os random source: {error}")));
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
    say!(
        "package_verified=true version={package_version} resources={}",
        declared.len()
    );

    // The fixed user data root (Owner-approved Round38 migration contract).
    let data_root = match af_composition::durable_takeover::user_data_root_path() {
        Ok(root) => root,
        Err(error) => fail("user_data_root_unavailable", &error.to_string()),
    };
    if let Err(error) = std::fs::create_dir_all(&data_root) {
        fail(
            "user_data_root_unusable",
            &format!("{}: {error}", data_root.display()),
        );
    }
    // AF-WIN-SEC section 2.3/2.4: host material may only live in the single
    // fixed per-user data root below the canonical profile base. Resolution,
    // not the string form, is compared, so a pre-planted directory junction at
    // that leaf is refused here instead of silently relocating the host data
    // (and its lifecycle material) into a directory with weaker access rules.
    match af_composition::platform::enforce_user_data_root_confinement(&data_root) {
        Ok(converged) => say!(
            "data_root_confinement=per_user_profile root={} basis={}",
            converged.display(),
            af_composition::platform::private_material_basis_id()
        ),
        Err(detail) => fail("host_root_not_profile_confined", &detail),
    }
    // The protection basis is recorded per generation, not implied: an override
    // base is legitimate for an isolated instance, but then the host material
    // inherits that directory's rules and the product says so out loud.
    let data_root_base_class = if af_composition::platform::base_is_default_profile() {
        "default_profile"
    } else {
        "operator_override"
    };
    if data_root_base_class == "operator_override" {
        warn(
            "host_data_root_base_overridden",
            "the user base is not the platform default per-user profile, so host lifecycle material inherits the override directory's access rules, which the product cannot verify",
        );
    }
    say!(
        "private_material_basis={} data_root_base_class={data_root_base_class}",
        af_composition::platform::private_material_basis_id()
    );
    // N2-02 §4.4 and §4.6: the data root is the parent of every private host
    // directory, so its own rule is established and verified before anything is
    // written below it. Confinement above proved *where* the object is; this proves
    // *who may open it*. The two checks are independent on purpose — passing one is
    // not evidence for the other.
    let data_root_rule = af_composition::platform::ensure_private_host_directory(&data_root, true)
        .unwrap_or_else(|detail| fail("user_data_root_unusable", &detail));
    say!(
        "data_root_private_rule={} hardened={}",
        data_root_rule.summary(),
        data_root_rule.hardened()
    );
    for dir in [
        "approved", "projects", "config", "logs", "backups", HOST_DIR,
    ] {
        make_private_dir(&data_root.join(dir), "user_data_root_unusable");
    }
    // N2-02 §4.4: material written before the adapter existed carries only the inherited
    // profile rule, which the read path now refuses. The launcher adopts exactly the
    // files it owns, reports each one, and fails closed if any cannot be adopted.
    adopt_legacy_private_material(&data_root);
    say!("data_root={}", data_root.display());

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
        say!("first_run_config_created={}", config_path.display());
    }
    let config = read_json(&config_path, "config_unreadable");
    let (port, language) = validate_config(&config);
    say!("config_ok port={port} language={language}");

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
            say_err!(
                "duplicate_start_refused: previous AgentFlow host (pid {pid}, generation {holder_generation}) is still running; close it first (Studio 页面右上角“关闭宿主”，或结束该进程)"
            );
            return ExitCode::from(2);
        }
        Err(af_composition::install_lock::LaunchLockRefusal::SurvivingBridge { pid }) => {
            say_err!(
                "duplicate_start_refused: the supervised bridge (pid {pid}) of a previous host is still running; close it first"
            );
            return ExitCode::from(2);
        }
        Err(af_composition::install_lock::LaunchLockRefusal::Contended) => {
            say_err!(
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
        // The signed exit receipt is the supervisor's own `Child::wait`
        // evidence and is authoritative on every platform. Only when it is
        // absent does the exact process identity have to prove the exit, which
        // Windows cannot do (no /proc) - there the launch fails closed instead
        // of pretending the bridge is gone.
        if verify_previous_exit(&host_dir, &key_hex, &previous) {
            say!(
                "previous_host_exit_verified generation={previous_state_generation} pid={previous_pid} exit_code=0"
            );
        } else {
            match af_composition::install_lock::require_bridge_exited(previous_pid, previous_start) {
                Ok(()) => {}
                Err(af_composition::install_lock::LaunchLockRefusal::SurvivingBridge { pid }) => {
                    say_err!(
                        "duplicate_start_refused: the bridge (pid {pid}) recorded in host state is still running"
                    );
                    return ExitCode::from(2);
                }
                Err(other) => fail(
                    "previous_host_exit_unproven",
                    &format!("the previous bridge identity cannot be resolved safely: {other:?}"),
                ),
            }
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
    say!("single_host_lock_acquired generation={generation}");

    // Fresh loopback access token for this launch (never written to logs).
    let token = random_hex(32, "token_unavailable");

    // Spawn exactly the package's own bridge — fixed program, fixed argument
    // set, no shell, no user input interpretation.
    let bridge = install_root
        .join("bin")
        .join(af_composition::platform::BRIDGE_BINARY_NAME);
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
        // AF-WIN-SEC section 2.5: the access token travels over the inherited
        // stdin pipe, never on the command line. `argv` is readable by any
        // local process through the process list, so an argv token would hand
        // the loopback RPC credential to an unrelated user.
        .arg("--token-stdin")
        .arg("--projects")
        .arg(data_root.join("projects"))
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|error| fail("bridge_spawn_failed", &format!("{error}")));
    {
        let mut stdin = child.stdin.take().unwrap_or_else(|| {
            fail(
                "token_delivery_failed",
                "the supervised bridge exposes no stdin pipe",
            )
        });
        stdin
            .write_all(token.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .unwrap_or_else(|error| {
                fail("token_delivery_failed", &format!("{error}"));
            });
        // Dropping the handle closes the write end; the bridge reads exactly
        // one line and then serves.
    }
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
            "pid_starttime": af_composition::install_lock::spawn_marker(bridge_pid),
            "started_at_ms": now_unix_ms(),
            "data_root": data_root.to_string_lossy(),
            // AF-WIN-SEC: the protection basis and the base class are recorded
            // with the generation that ran under them, so a reviewer never has
            // to infer which access rules applied.
            "private_material_basis": af_composition::platform::private_material_basis_id(),
            "data_root_base_class": data_root_base_class,
            "private_material_rule": "verified",
            "data_root_hardened": data_root_rule.hardened(),
        })
        .to_string(),
        "host_state_write_failed",
    );
    say!(
        "studio_url=http://127.0.0.1:{port}/ access_token={token} (把访问令牌粘贴到页面“设置”中的令牌输入框)"
    );
    say!("stop_hint=在 Studio 页面点击“关闭宿主”，或在终端按 Ctrl+C");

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
                Ok(run_ids) => say!("supervised_run_receipts={}", run_ids.len()),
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
                        say!("supervised_collab_receipts minted={minted} skipped={skipped}");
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
        say!("host_exit_verified generation={generation} pid={bridge_pid} exit_code=0");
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
