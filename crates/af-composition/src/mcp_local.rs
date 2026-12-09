//! Round28's explicitly authorized, project-owned local MCP experiment.
//!
//! The client can launch only the fixed `af-mcp-local-round28` binary beside
//! the current host binary (or beside `deps` for an integration test). It uses
//! direct `std::process::Command` execution, no arguments, an empty environment,
//! a fixed working directory and newline-delimited JSON-RPC over piped stdio.
//! The fixed server exposes exactly two pure data functions. Neither side opens
//! files, sockets, credentials or arbitrary programs on behalf of a tool call.
//!
//! This is an experimental host binding, not a new formal protocol, HashV1
//! domain, opcode, journal event, release feature or remote MCP connector.

use crate::adapter::{
    AdapterFault, AdapterIdentity, AdapterKind, AdapterRegistry, ToolAdapter, ToolRequest,
    ToolResult, adapter_digest,
};
use crate::error::CompositionError;
use crate::extension::SideEffectClass;
use crate::mcp::{
    MCP_PROTOCOL_VERSION, McpAdmission, McpServerIdentity, McpToolCandidate, McpToolGrant,
    admit_candidate, decode_tool_result, encode_tool_call,
};
use crate::structured::NativeValue;
use af_durability::journal::internal_sha2;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const ROUND28_MCP_GRANT_ID: &str = "AF-R28-MCP-GRANT-001";
pub const ROUND28_MCP_GRANT_SOURCE_SHA256: &str =
    "58cd251ea488959d0a473153daa091a0d93c06e3a5bc5f8c08bdc5013601e5b0";
pub const MCP_LOCAL_LIVE_EXECUTION: &str = "AUTHORIZED_LOCAL_STDIO_EXPERIMENT";
pub const MCP_LOCAL_SERVER_BINARY: &str = "af-mcp-local-round28";
pub const MCP_LOCAL_SERVER_ID: &str = "round28-local-data";
pub const MCP_LOCAL_SERVER_VERSION: &str = "1.0.0";
pub const MCP_LOCAL_ADAPTER_ID: &str = "local-mcp-round28";
pub const MCP_LOCAL_ADAPTER_VERSION: &str = "1.0.0";
pub const MCP_LOCAL_MAX_TOOL_KINDS: usize = 2;
pub const MCP_LOCAL_MAX_TOOL_CALLS: usize = 16;
pub const MCP_LOCAL_MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MCP_LOCAL_MAX_LEDGER_MESSAGES: usize = 20;
pub const MCP_LOCAL_CALL_TIMEOUT_MS: u64 = 5000;
pub const MCP_LOCAL_CALL_TIMEOUT: Duration = Duration::from_millis(MCP_LOCAL_CALL_TIMEOUT_MS);
const MCP_LOCAL_MAX_SERVER_BINARY_BYTES: u64 = 256 * 1024 * 1024;
const MCP_LOCAL_GRANT_BEGIN: &[u8] = b"<!-- AF-R28-MCP-GRANT-001-BEGIN -->\n";
const MCP_LOCAL_GRANT_END: &[u8] = b"<!-- AF-R28-MCP-GRANT-001-END -->";

static MCP_LOCAL_PROCESS_ACTIVE: AtomicBool = AtomicBool::new(false);
static MCP_LOCAL_PROCESS_TOOL_CALLS: AtomicUsize = AtomicUsize::new(0);

fn error(code: &'static str, message: impl Into<String>) -> CompositionError {
    CompositionError::new(code, message)
}

fn hex_digest(bytes: &[u8]) -> String {
    internal_sha2(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut output, byte| {
            write!(output, "{byte:02x}").expect("writing to a String cannot fail");
            output
        })
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("af-composition has a workspace root")
        .to_path_buf()
}

fn grant_path() -> PathBuf {
    workspace_root()
        .join("engineering")
        .join("policies")
        .join("round28-mcp-local-grant.md")
}

fn binary_digest_path() -> PathBuf {
    workspace_root()
        .join(".round28")
        .join("local-server-binary.sha256")
}

/// The only executable path the live client can derive. No request, project
/// asset or Studio parameter can replace it.
pub fn fixed_server_binary_path() -> Result<PathBuf, CompositionError> {
    let executable = std::env::current_exe().map_err(|_| {
        error(
            "mcp_host_rejected",
            "current host executable is unavailable",
        )
    })?;
    let directory = executable.parent().ok_or_else(|| {
        error(
            "mcp_host_rejected",
            "current host executable has no directory",
        )
    })?;
    let target_directory = if directory.file_name().and_then(|name| name.to_str()) == Some("deps") {
        directory.parent().ok_or_else(|| {
            error(
                "mcp_host_rejected",
                "integration-test host has no target directory",
            )
        })?
    } else {
        directory
    };
    Ok(target_directory.join(MCP_LOCAL_SERVER_BINARY))
}

fn read_bounded(path: &Path, cap: u64, code: &'static str) -> Result<Vec<u8>, CompositionError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| error(code, "required pinned file is unavailable"))?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() || metadata.len() > cap
    {
        return Err(error(code, "pinned file is not a bounded regular file"));
    }
    let file = fs::File::open(path).map_err(|_| error(code, "pinned file cannot be opened"))?;
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| error(code, "pinned file cannot be read"))?;
    if bytes.len() as u64 > cap {
        return Err(error(code, "pinned file exceeds its byte ceiling"));
    }
    Ok(bytes)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Verifies the exact current-session Owner text, rather than treating the mere
/// existence of a policy path as authorization.
pub fn verify_fixed_owner_grant() -> Result<(), CompositionError> {
    let bytes = read_bounded(
        &grant_path(),
        MCP_LOCAL_MAX_MESSAGE_BYTES as u64,
        "mcp_grant_rejected",
    )?;
    let begin = find_subslice(&bytes, MCP_LOCAL_GRANT_BEGIN)
        .map(|index| index + MCP_LOCAL_GRANT_BEGIN.len())
        .ok_or_else(|| error("mcp_grant_rejected", "Owner grant begin marker is missing"))?;
    let end = find_subslice(&bytes, MCP_LOCAL_GRANT_END)
        .filter(|end| *end > begin)
        .ok_or_else(|| error("mcp_grant_rejected", "Owner grant end marker is missing"))?;
    let original = bytes[begin..end]
        .strip_suffix(b"\n")
        .unwrap_or(&bytes[begin..end]);
    if hex_digest(original) != ROUND28_MCP_GRANT_SOURCE_SHA256 {
        return Err(error(
            "mcp_grant_rejected",
            "Owner authorization source digest does not match the admitted grant",
        ));
    }
    Ok(())
}

fn expected_binary_digest() -> Result<String, CompositionError> {
    let bytes = read_bounded(
        binary_digest_path().as_path(),
        65,
        "mcp_binary_pin_rejected",
    )?;
    let text = String::from_utf8(bytes)
        .map_err(|_| error("mcp_binary_pin_rejected", "binary digest is not UTF-8"))?;
    let digest = text.strip_suffix('\n').unwrap_or(&text);
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(error(
            "mcp_binary_pin_rejected",
            "binary pin must contain exactly one lowercase SHA-256 digest",
        ));
    }
    Ok(digest.to_owned())
}

/// Fixed identity and operating-system launch settings, all established before
/// `Command::spawn`. Tool schemas and data limits are separately fixed by
/// [`expected_tool_declarations`] and checked again against live discovery.
#[derive(Debug, Clone)]
pub struct McpLocalLaunchContract {
    pub server: McpServerIdentity,
    pub binary_path: PathBuf,
    pub binary_sha256: String,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
    pub environment_whitelist: Vec<String>,
}

impl McpLocalLaunchContract {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "grant_id": ROUND28_MCP_GRANT_ID,
            "grant_source_sha256": ROUND28_MCP_GRANT_SOURCE_SHA256,
            "server_id": self.server.server_id,
            "server_version": self.server.server_version,
            "protocol_version": self.server.protocol_version,
            "server_host_binding": self.server.host_binding,
            "transport": "fixed-stdio-jsonrpc",
            "binary_path": self.binary_path,
            "binary_sha256": self.binary_sha256,
            "arguments": self.arguments,
            "working_directory": self.working_directory,
            "environment_whitelist": self.environment_whitelist,
            "tool_names": ["text_search", "validate_compare"],
            "tool_schemas": expected_tool_declarations(),
            "data_scope": {
                "text_search": "request text <=16384 UTF-8 bytes; query 1..=1024 bytes; at most 16 matches",
                "validate_compare": "two request strings <=16384 bytes each; optional bounded JSON rules <=4096 bytes",
                "filesystem": false,
                "network": false,
                "credentials": false
            },
            "max_tool_calls": MCP_LOCAL_MAX_TOOL_CALLS,
            "max_concurrent_calls": 1,
            "max_message_bytes_including_newline": MCP_LOCAL_MAX_MESSAGE_BYTES,
            "call_timeout_ms": MCP_LOCAL_CALL_TIMEOUT.as_millis(),
        })
    }
}

/// Verifies the fixed regular file and its expected SHA-256 without launching
/// anything. A wrong caller-supplied digest therefore provides a safe negative
/// admission probe, not a way to select another executable.
pub fn verify_fixed_server_binary(expected_sha256: &str) -> Result<PathBuf, CompositionError> {
    let path = fixed_server_binary_path()?;
    let bytes = read_bounded(
        &path,
        MCP_LOCAL_MAX_SERVER_BINARY_BYTES,
        "mcp_binary_rejected",
    )?;
    let canonical = fs::canonicalize(&path).map_err(|_| {
        error(
            "mcp_binary_rejected",
            "server binary cannot be canonicalized",
        )
    })?;
    if canonical != path || hex_digest(&bytes) != expected_sha256 {
        return Err(error(
            "mcp_binary_rejected",
            "server path or binary SHA-256 does not match the fixed admission contract",
        ));
    }
    Ok(path)
}

fn fixed_launch_contract() -> Result<McpLocalLaunchContract, CompositionError> {
    verify_fixed_owner_grant()?;
    let binary_sha256 = expected_binary_digest()?;
    let binary_path = verify_fixed_server_binary(&binary_sha256)?;
    let server = McpServerIdentity::new(
        MCP_LOCAL_SERVER_ID,
        MCP_PROTOCOL_VERSION,
        MCP_LOCAL_SERVER_VERSION,
        "local-stdio",
    )?;
    let contract = McpLocalLaunchContract {
        server,
        binary_path,
        binary_sha256,
        arguments: Vec::new(),
        working_directory: workspace_root(),
        environment_whitelist: Vec::new(),
    };
    if !contract.working_directory.is_dir() {
        return Err(error(
            "mcp_launch_rejected",
            "fixed server working directory is unavailable",
        ));
    }
    Ok(contract)
}

/// The complete, closed discovery contract. The server and client both use this
/// function; a changed live declaration fails before adapter registration.
#[must_use]
pub fn expected_tool_declarations() -> Vec<Value> {
    vec![
        json!({
            "name": "text_search",
            "version": "1.0.0",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "text": {"type": "string", "minLength": 1, "maxLength": 16384},
                    "query": {"type": "string", "minLength": 1, "maxLength": 1024},
                    "ignore_case": {"type": "boolean"},
                    "max_results": {"type": "integer", "minimum": 0, "maximum": 16}
                },
                "required": ["text", "query"]
            },
            "outputSchema": {"type": "string", "maxLength": MCP_LOCAL_MAX_MESSAGE_BYTES}
        }),
        json!({
            "name": "validate_compare",
            "version": "1.0.0",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "left": {"type": "string", "minLength": 1, "maxLength": 16384},
                    "right": {"type": "string", "minLength": 1, "maxLength": 16384},
                    "parse_json": {"type": "boolean"},
                    "expect_equal": {"type": "boolean"},
                    "required": {"type": "string", "minLength": 1, "maxLength": 4096}
                },
                "required": ["left", "right"]
            },
            "outputSchema": {"type": "string", "maxLength": MCP_LOCAL_MAX_MESSAGE_BYTES}
        }),
    ]
}

#[derive(Debug)]
struct IoExchange {
    body: Vec<u8>,
    expects_response: bool,
}

/// One bounded lifecycle/transport receipt. Payloads are represented by digest
/// and size, so credentials or tool text cannot leak through evidence output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpLocalMessageRecord {
    pub sequence: usize,
    pub phase: &'static str,
    pub method: String,
    pub id: Option<String>,
    pub request_bytes: usize,
    pub response_bytes: usize,
    pub request_sha256: String,
    pub response_sha256: Option<String>,
    pub elapsed_ms: u128,
    pub outcome: String,
    pub error_code: Option<String>,
}

impl McpLocalMessageRecord {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "sequence": self.sequence,
            "phase": self.phase,
            "method": self.method,
            "id": self.id,
            "request_bytes": self.request_bytes,
            "response_bytes": self.response_bytes,
            "request_sha256": self.request_sha256,
            "response_sha256": self.response_sha256,
            "elapsed_ms": self.elapsed_ms,
            "outcome": self.outcome,
            "error_code": self.error_code,
        })
    }
}

#[derive(Debug, Default)]
struct ProcessObservation {
    clean_exit: Option<bool>,
    reaped: bool,
    io_joined: bool,
    cleanup_pending: bool,
}

struct McpLocalConnection {
    contract: McpLocalLaunchContract,
    child: Option<Arc<Mutex<Option<Child>>>>,
    outbound: Option<Sender<IoExchange>>,
    inbound: Option<Receiver<Result<Vec<u8>, &'static str>>>,
    io_thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    kill_requested: Arc<AtomicBool>,
    observation: Arc<Mutex<ProcessObservation>>,
    reaper_started: bool,
    reaper_reply: Option<Receiver<()>>,
    records: Vec<McpLocalMessageRecord>,
    tool_calls: usize,
    process_id: u32,
    closed: bool,
}

impl McpLocalConnection {
    fn connect_fixed() -> Result<Self, CompositionError> {
        let contract = fixed_launch_contract()?;
        if MCP_LOCAL_PROCESS_ACTIVE
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(error(
                "mcp_process_limit",
                "the single authorized local MCP server process is already active",
            ));
        }
        let spawned = Command::new(&contract.binary_path)
            .args(&contract.arguments)
            .current_dir(&contract.working_directory)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = spawned else {
            MCP_LOCAL_PROCESS_ACTIVE.store(false, Ordering::Release);
            return Err(error(
                "mcp_spawn_failed",
                "the pinned local MCP server could not be started",
            ));
        };
        let process_id = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let (Some(stdin), Some(stdout)) = (stdin, stdout) else {
            let child = Arc::new(Mutex::new(Some(child)));
            let observation = Arc::new(Mutex::new(ProcessObservation::default()));
            let kill_requested = Arc::new(AtomicBool::new(true));
            let _ = spawn_reaper(
                child,
                Arc::new(Mutex::new(None)),
                false,
                observation,
                kill_requested,
                true,
            );
            return Err(error(
                "mcp_stdio_rejected",
                "server stdin/stdout are not both piped",
            ));
        };
        let (outbound_tx, outbound_rx) = mpsc::channel::<IoExchange>();
        let (inbound_tx, inbound_rx) = mpsc::channel::<Result<Vec<u8>, &'static str>>();
        let io_thread = thread::spawn(move || stdio_loop(stdin, stdout, outbound_rx, inbound_tx));
        let mut connection = Self {
            contract,
            child: Some(Arc::new(Mutex::new(Some(child)))),
            outbound: Some(outbound_tx),
            inbound: Some(inbound_rx),
            io_thread: Arc::new(Mutex::new(Some(io_thread))),
            kill_requested: Arc::new(AtomicBool::new(false)),
            observation: Arc::new(Mutex::new(ProcessObservation::default())),
            reaper_started: false,
            reaper_reply: None,
            records: Vec::new(),
            tool_calls: 0,
            process_id,
            closed: false,
        };
        if let Err(failure) = connection.initialize() {
            connection.force_stop();
            return Err(failure);
        }
        Ok(connection)
    }

    fn initialize(&mut self) -> Result<(), CompositionError> {
        let response = self.transact(
            "initialize",
            &json!({
                "jsonrpc": "2.0",
                "id": "r28-init-1",
                "method": "initialize",
                "params": {
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "af-round28-local-adapter", "version": "1.0.0"}
                }
            }),
            true,
        )?;
        let result = response
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|object| object.get("result"))
            .and_then(Value::as_object)
            .ok_or_else(|| error("mcp_protocol_rejected", "initialize result is missing"))?;
        let expected: BTreeSet<&str> = ["protocolVersion", "capabilities", "serverInfo"]
            .into_iter()
            .collect();
        if result.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected
            || result.get("protocolVersion").and_then(Value::as_str) != Some(MCP_PROTOCOL_VERSION)
            || result.get("capabilities") != Some(&json!({"tools": {"listChanged": false}}))
            || result.get("serverInfo")
                != Some(&json!({"name": MCP_LOCAL_SERVER_ID, "version": MCP_LOCAL_SERVER_VERSION}))
        {
            return Err(error(
                "mcp_server_mismatch",
                "live initialize identity or capabilities differ from the fixed server",
            ));
        }
        self.transact(
            "initialized",
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            false,
        )?;
        Ok(())
    }

    fn discover(&mut self) -> Result<Vec<McpToolCandidate>, CompositionError> {
        let response = self.transact(
            "discovery",
            &json!({"jsonrpc": "2.0", "id": "r28-list-1", "method": "tools/list", "params": {}}),
            true,
        )?;
        let result = response
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|object| object.get("result"))
            .and_then(Value::as_object)
            .ok_or_else(|| error("mcp_protocol_rejected", "tools/list result is missing"))?;
        if result.len() != 1 {
            return Err(error(
                "mcp_protocol_rejected",
                "tools/list result admits only the tools field",
            ));
        }
        let declarations = result
            .get("tools")
            .and_then(Value::as_array)
            .ok_or_else(|| error("mcp_protocol_rejected", "tools/list tools must be an array"))?;
        if declarations.len() != MCP_LOCAL_MAX_TOOL_KINDS {
            return Err(error(
                "mcp_tool_set_rejected",
                "the local experiment admits exactly two tool declarations",
            ));
        }
        let mut expected = expected_tool_declarations();
        expected.sort_by(|left, right| {
            left["name"]
                .as_str()
                .unwrap_or_default()
                .cmp(right["name"].as_str().unwrap_or_default())
        });
        let mut actual = declarations.clone();
        actual.sort_by(|left, right| {
            left["name"]
                .as_str()
                .unwrap_or_default()
                .cmp(right["name"].as_str().unwrap_or_default())
        });
        if actual != expected {
            return Err(error(
                "mcp_declaration_changed",
                "live tools/list schemas do not match the pre-launch fixed schemas",
            ));
        }
        expected
            .iter()
            .map(|declaration| {
                McpToolCandidate::discover(self.contract.server.clone(), declaration)
            })
            .collect()
    }

    fn has_child(&self) -> bool {
        self.child
            .as_ref()
            .is_some_and(|child| child.lock().ok().is_some_and(|child| child.is_some()))
    }

    #[allow(clippy::too_many_lines)]
    fn transact(
        &mut self,
        phase: &'static str,
        message: &Value,
        expects_response: bool,
    ) -> Result<Option<Value>, CompositionError> {
        if self.closed || !self.has_child() {
            return Err(error(
                "mcp_connection_closed",
                "local MCP connection is closed",
            ));
        }
        if self.records.len() >= MCP_LOCAL_MAX_LEDGER_MESSAGES {
            return Err(error(
                "mcp_lifecycle_limit",
                "the bounded local MCP message ledger is full",
            ));
        }
        let started = Instant::now();
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let id = message.get("id").and_then(Value::as_str).map(str::to_owned);
        let encoded = serde_json::to_vec(&message)
            .map_err(|_| error("mcp_protocol_rejected", "request is not serializable"))?;
        let request_bytes = encoded.len().saturating_add(1);
        let request_sha256 = hex_digest(&encoded);
        let mut response_bytes = 0usize;
        let mut response_sha256 = None;
        let outcome = (|| -> Result<Option<Value>, CompositionError> {
            if request_bytes > MCP_LOCAL_MAX_MESSAGE_BYTES {
                return Err(error(
                    "mcp_message_limit",
                    "framed JSON-RPC request exceeds 64 KiB",
                ));
            }
            let outbound = self
                .outbound
                .as_ref()
                .ok_or_else(|| error("mcp_connection_closed", "stdio sender is closed"))?;
            let inbound = self
                .inbound
                .as_ref()
                .ok_or_else(|| error("mcp_connection_closed", "stdio receiver is closed"))?;
            outbound
                .send(IoExchange {
                    body: encoded,
                    expects_response,
                })
                .map_err(|_| error("mcp_stdio_failed", "stdio request could not be queued"))?;
            let reply = inbound
                .recv_timeout(MCP_LOCAL_CALL_TIMEOUT)
                .map_err(|failure| {
                    if matches!(failure, mpsc::RecvTimeoutError::Timeout) {
                        error("mcp_timeout", "local MCP exchange exceeded five seconds")
                    } else {
                        error("mcp_stdio_failed", "stdio response channel disconnected")
                    }
                })?;
            let body = reply.map_err(|code| error(code, "bounded stdio exchange failed"))?;
            if !expects_response {
                if !body.is_empty() {
                    return Err(error(
                        "mcp_protocol_rejected",
                        "a notification must not have a response body",
                    ));
                }
                return Ok(None);
            }
            response_bytes = body.len().saturating_add(1);
            response_sha256 = Some(hex_digest(&body));
            let response: Value = serde_json::from_slice(&body)
                .map_err(|_| error("mcp_protocol_rejected", "response is not valid JSON"))?;
            let object = response
                .as_object()
                .ok_or_else(|| error("mcp_protocol_rejected", "response must be an object"))?;
            let legal: BTreeSet<&str> = ["jsonrpc", "id", "result", "error"].into_iter().collect();
            if !object.keys().all(|key| legal.contains(key.as_str())) {
                return Err(error(
                    "mcp_protocol_rejected",
                    "response has unknown fields",
                ));
            }
            let expected_id = id.as_deref().ok_or_else(|| {
                error(
                    "mcp_protocol_rejected",
                    "request requiring a response needs an id",
                )
            })?;
            let result_count = usize::from(object.contains_key("result"))
                + usize::from(object.contains_key("error"));
            if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
                || object.get("id").and_then(Value::as_str) != Some(expected_id)
                || result_count != 1
            {
                return Err(error(
                    "mcp_protocol_rejected",
                    "JSON-RPC version, id or result/error identity mismatch",
                ));
            }
            Ok(Some(response))
        })();
        let terminal_failure = outcome.is_err();
        let error_code = outcome
            .as_ref()
            .err()
            .map(|failure| failure.code().to_owned());
        let record = McpLocalMessageRecord {
            sequence: self.records.len() + 1,
            phase,
            method,
            id,
            request_bytes,
            response_bytes,
            request_sha256,
            response_sha256,
            elapsed_ms: started.elapsed().as_millis(),
            outcome: if outcome.is_ok() { "ok" } else { "rejected" }.to_owned(),
            error_code,
        };
        self.records.push(record);
        if terminal_failure {
            // A framing, I/O, identity or timeout failure closes the transport.
            // Continuing after an ambiguous exchange could otherwise pair a
            // later request with a stale response.
            self.force_stop();
        }
        outcome
    }

    fn call_tool(
        &mut self,
        admission: &McpAdmission,
        request: &ToolRequest,
        arguments: &Value,
    ) -> Result<ToolResult, CompositionError> {
        if self.closed || !self.has_child() {
            return Err(error(
                "mcp_connection_closed",
                "local MCP connection is closed",
            ));
        }
        validate_server_arguments(&admission.tool_name, arguments)
            .map_err(|message| error("mcp_invocation_rejected", message))?;
        let invocation = encode_tool_call(admission, request, arguments)?;
        MCP_LOCAL_PROCESS_TOOL_CALLS
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MCP_LOCAL_MAX_TOOL_CALLS).then_some(count + 1)
            })
            .map_err(|_| {
                error(
                    "mcp_call_budget_exhausted",
                    "the process-wide sixteen-call local MCP experiment budget is exhausted",
                )
            })?;
        // Count before I/O: a send failure or timeout can never free a slot for
        // an automatic retry or a fresh-session reset. No retry path exists.
        self.tool_calls += 1;
        let response = self
            .transact("tool_call", &invocation, true)?
            .ok_or_else(|| {
                error(
                    "mcp_protocol_rejected",
                    "tools/call requires a JSON-RPC response",
                )
            })?;
        let decoded = decode_tool_result(admission, &request.invocation_id, &response);
        if decoded.is_err() {
            self.force_stop();
        }
        decoded
    }

    fn status_json(&self) -> Value {
        let observation = self.observation.lock().ok();
        let clean_exit = observation.as_ref().and_then(|row| row.clean_exit);
        let reaped = observation.as_ref().is_some_and(|row| row.reaped);
        let io_joined = observation.as_ref().is_some_and(|row| row.io_joined);
        let cleanup_pending = observation.as_ref().is_none_or(|row| row.cleanup_pending);
        json!({
            "grant_id": ROUND28_MCP_GRANT_ID,
            "mode": MCP_LOCAL_LIVE_EXECUTION,
            "contract": self.contract.to_json(),
            "process_id": self.process_id,
            "process_active": usize::from(MCP_LOCAL_PROCESS_ACTIVE.load(Ordering::Acquire)),
            "max_processes": 1,
            "closed": self.closed,
            "clean_exit": clean_exit,
            "reaped": reaped,
            "io_joined": io_joined,
            "cleanup_pending": cleanup_pending,
            "connection_tool_calls_attempted": self.tool_calls,
            "tool_calls_attempted": MCP_LOCAL_PROCESS_TOOL_CALLS.load(Ordering::Acquire),
            "tool_calls_remaining": MCP_LOCAL_MAX_TOOL_CALLS.saturating_sub(
                MCP_LOCAL_PROCESS_TOOL_CALLS.load(Ordering::Acquire)
            ),
            "tool_call_budget_scope": "host-process; never reset by reconnect or session replacement",
            "max_tool_calls": MCP_LOCAL_MAX_TOOL_CALLS,
            "max_concurrent_calls": 1,
            "message_records": self.records.iter().map(McpLocalMessageRecord::to_json).collect::<Vec<_>>(),
        })
    }

    fn checked_close_status(&mut self) -> Result<Value, CompositionError> {
        let status = self.status_json();
        if status["clean_exit"] == Value::Bool(true)
            && status["reaped"] == Value::Bool(true)
            && status["io_joined"] == Value::Bool(true)
            && status["cleanup_pending"] == Value::Bool(false)
        {
            return Ok(status);
        }
        if status["reaped"] != Value::Bool(true) {
            self.kill_requested.store(true, Ordering::Release);
            if !self.reaper_started {
                self.force_stop();
            }
        }
        Err(error(
            if status["clean_exit"] == Value::Bool(false) {
                "mcp_server_exit_rejected"
            } else {
                "mcp_cleanup_pending"
            },
            "server or stdio cleanup is not complete and cannot be reported as a clean close",
        ))
    }

    fn shutdown(&mut self) -> Result<Value, CompositionError> {
        if self.closed {
            return self.checked_close_status();
        }
        let started = Instant::now();
        let deadline = started + MCP_LOCAL_CALL_TIMEOUT;
        let response = self.transact(
            "shutdown",
            &json!({"jsonrpc": "2.0", "id": "r28-shutdown-1", "method": "shutdown", "params": {}}),
            true,
        );
        let response = match response {
            Ok(response) => response,
            Err(failure) => {
                self.force_stop();
                return Err(failure);
            }
        };
        let valid = response.as_ref().and_then(|value| value.get("result"))
            == Some(&json!({"closed": true}));
        if !valid {
            self.force_stop();
            return Err(error(
                "mcp_protocol_rejected",
                "shutdown result does not acknowledge the fixed close",
            ));
        }
        if let Err(failure) = self.reap(false, deadline) {
            self.kill_requested.store(true, Ordering::Release);
            if !self.reaper_started {
                self.force_stop();
            }
            return Err(failure);
        }
        self.checked_close_status()
    }

    fn reap(&mut self, kill: bool, deadline: Instant) -> Result<(), CompositionError> {
        self.closed = true;
        self.outbound = None;
        self.inbound = None;
        if kill {
            self.kill_requested.store(true, Ordering::Release);
        }
        if !self.reaper_started {
            let child = self.child.clone().ok_or_else(|| {
                error(
                    "mcp_cleanup_pending",
                    "the child handle is no longer available",
                )
            })?;
            let reply = spawn_reaper(
                child,
                Arc::clone(&self.io_thread),
                true,
                Arc::clone(&self.observation),
                Arc::clone(&self.kill_requested),
                kill,
            )?;
            self.reaper_started = true;
            self.reaper_reply = Some(reply);
        }
        // Reaper creation is part of the same absolute close deadline.
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return if kill {
                Ok(())
            } else {
                Err(error(
                    "mcp_timeout",
                    "the five-second close deadline has expired",
                ))
            };
        }
        let reply = self.reaper_reply.as_ref().ok_or_else(|| {
            error(
                "mcp_cleanup_pending",
                "the reaper completion channel is unavailable",
            )
        })?;
        match reply.recv_timeout(wait) {
            Ok(()) => {
                self.reaper_reply = None;
                Ok(())
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(error(
                "mcp_timeout",
                "server cleanup exceeded the absolute close deadline",
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let clean = self.observation.lock().ok().is_some_and(|observation| {
                    observation.reaped && observation.io_joined && !observation.cleanup_pending
                });
                if clean {
                    Ok(())
                } else {
                    Err(error(
                        "mcp_cleanup_pending",
                        "server cleanup is unfinished; the process gate remains fail-closed",
                    ))
                }
            }
        }
    }

    fn force_stop(&mut self) {
        self.kill_requested.store(true, Ordering::Release);
        if !self.reaper_started {
            // Never wait or join on the tool caller. The reaper owns any
            // uncertain wait and releases the process gate only after exit.
            let _ = self.reap(true, Instant::now());
        }
    }
}

impl Drop for McpLocalConnection {
    fn drop(&mut self) {
        self.force_stop();
    }
}

/// Owns uncertain process waiting outside the five-second tool caller. The
/// process gate is released only after `try_wait` has actually reaped the child.
/// A persistent OS wait failure therefore leaves cleanup pending and blocks a
/// second process instead of forgetting a potentially live server.
fn spawn_reaper(
    child: Arc<Mutex<Option<Child>>>,
    io_thread: Arc<Mutex<Option<JoinHandle<()>>>>,
    io_expected: bool,
    observation: Arc<Mutex<ProcessObservation>>,
    kill_requested: Arc<AtomicBool>,
    kill_now: bool,
) -> Result<Receiver<()>, CompositionError> {
    if let Ok(mut row) = observation.lock() {
        row.cleanup_pending = true;
    }
    if kill_now {
        kill_requested.store(true, Ordering::Release);
        if let Ok(mut slot) = child.lock()
            && let Some(child) = slot.as_mut()
        {
            let _ = child.kill();
        }
    }
    let (reply_tx, reply_rx) = mpsc::channel();
    thread::Builder::new()
        .name("af-r28-mcp-reaper".to_owned())
        .spawn(move || {
            let mut child = match child.lock() {
                Ok(mut slot) => slot.take(),
                Err(_) => None,
            };
            let Some(mut child) = child.take() else {
                return;
            };
            loop {
                if kill_requested.load(Ordering::Acquire) {
                    let _ = child.kill();
                }
                if let Ok(Some(status)) = child.try_wait() {
                    if let Ok(mut row) = observation.lock() {
                        row.clean_exit = Some(status.success());
                        row.reaped = true;
                    }
                    MCP_LOCAL_PROCESS_ACTIVE.store(false, Ordering::Release);
                    break;
                }
                thread::sleep(Duration::from_millis(2));
            }
            let io_joined = if io_expected {
                match io_thread.lock() {
                    Ok(mut slot) => match slot.take() {
                        Some(handle) => {
                            // Both Ok and a caught thread panic are joined and
                            // no longer runnable. A missing handle is unknown.
                            let _ = handle.join();
                            true
                        }
                        None => false,
                    },
                    Err(_) => false,
                }
            } else {
                true
            };
            if let Ok(mut row) = observation.lock() {
                row.io_joined = io_joined;
                row.cleanup_pending = !io_joined;
            }
            let _ = reply_tx.send(());
        })
        .map_err(|_| {
            error(
                "mcp_cleanup_pending",
                "cleanup thread could not start; the process gate remains fail-closed",
            )
        })?;
    Ok(reply_rx)
}

#[allow(clippy::needless_pass_by_value)] // channel ownership moves into the dedicated I/O thread
fn stdio_loop(
    mut stdin: ChildStdin,
    mut stdout: ChildStdout,
    requests: Receiver<IoExchange>,
    replies: Sender<Result<Vec<u8>, &'static str>>,
) {
    while let Ok(exchange) = requests.recv() {
        let result = (|| -> Result<Vec<u8>, &'static str> {
            stdin
                .write_all(&exchange.body)
                .and_then(|()| stdin.write_all(b"\n"))
                .and_then(|()| stdin.flush())
                .map_err(|_| "mcp_stdio_failed")?;
            if exchange.expects_response {
                read_bounded_line(&mut stdout)
            } else {
                Ok(Vec::new())
            }
        })();
        if replies.send(result).is_err() {
            break;
        }
    }
}

fn read_bounded_line(reader: &mut impl Read) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(0) | Err(_) => return Err("mcp_stdio_failed"),
            Ok(1) if byte[0] == b'\n' => return Ok(bytes),
            Ok(1) => {
                bytes.push(byte[0]);
                if bytes.len().saturating_add(1) > MCP_LOCAL_MAX_MESSAGE_BYTES {
                    return Err("mcp_message_limit");
                }
            }
            Ok(_) => unreachable!("one-byte reads cannot return more than one byte"),
        }
    }
}

fn native_json(value: NativeValue) -> Value {
    match value {
        NativeValue::String(text) => Value::String(text),
        NativeValue::Int(number) => Value::from(number),
        NativeValue::Bool(boolean) => Value::Bool(boolean),
        NativeValue::List(items) => Value::Array(items.into_iter().map(native_json).collect()),
        NativeValue::Fields(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(name, value)| (name, native_json(value)))
                .collect(),
        ),
    }
}

fn arguments_for(
    admission: &McpAdmission,
    request: &ToolRequest,
) -> Result<Value, CompositionError> {
    let values = admission.definition.validate_params(&request.args)?;
    Ok(Value::Object(
        values
            .into_iter()
            .map(|(name, value)| (name, native_json(value)))
            .collect(),
    ))
}

fn live_fault(failure: &CompositionError) -> AdapterFault {
    match failure.code() {
        "mcp_timeout" => AdapterFault::Timeout,
        "mcp_call_budget_exhausted" | "mcp_connection_closed" | "mcp_process_limit" => {
            AdapterFault::Capability
        }
        "mcp_message_limit" | "mcp_limit_rejected" | "local_output_limit" => {
            AdapterFault::OutputLimit
        }
        "mcp_invocation_rejected"
        | "tool_param_malformed"
        | "tool_param_duplicate"
        | "tool_param_unknown"
        | "tool_param_missing"
        | "tool_param_limit_rejected"
        | "tool_param_type_rejected"
        | "tool_request_limit_rejected" => AdapterFault::BadParameters,
        _ => AdapterFault::IllegalResponse,
    }
}

/// One live adapter implementation shared by both fixed tool definitions. Its
/// mutex provides the single-outstanding-call rule across all worker users.
pub struct McpLocalToolAdapter {
    identity: AdapterIdentity,
    connection: Arc<Mutex<McpLocalConnection>>,
    admissions: OnceLock<BTreeMap<String, McpAdmission>>,
}

impl std::fmt::Debug for McpLocalToolAdapter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("McpLocalToolAdapter")
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl McpLocalToolAdapter {
    fn new(
        contract: &McpLocalLaunchContract,
        connection: Arc<Mutex<McpLocalConnection>>,
        candidates: &[McpToolCandidate],
    ) -> Self {
        let canonical = json!({
            "adapter": "local-mcp-stdio@1",
            "id": MCP_LOCAL_ADAPTER_ID,
            "version": MCP_LOCAL_ADAPTER_VERSION,
            "grant_id": ROUND28_MCP_GRANT_ID,
            "launch": contract.to_json(),
            "candidates": candidates.iter().map(|candidate| candidate.candidate_digest.clone()).collect::<Vec<_>>(),
        });
        Self {
            identity: AdapterIdentity {
                id: MCP_LOCAL_ADAPTER_ID.to_owned(),
                version: MCP_LOCAL_ADAPTER_VERSION.to_owned(),
                contract_pin: AdapterIdentity::pin_for(
                    MCP_LOCAL_ADAPTER_ID,
                    MCP_LOCAL_ADAPTER_VERSION,
                ),
                kind: AdapterKind::Tool,
                implementation_digest: adapter_digest(&canonical),
                capabilities: vec![
                    "tool_invocation".to_owned(),
                    "local_data_read".to_owned(),
                    "effect:pure".to_owned(),
                    "host:in-process-worker".to_owned(),
                    "mcp:fixed-local-stdio".to_owned(),
                ],
            },
            connection,
            admissions: OnceLock::new(),
        }
    }

    fn seal(&self, admissions: Vec<McpAdmission>) -> Result<(), CompositionError> {
        let rows = admissions
            .into_iter()
            .map(|admission| (admission.definition.tool_id.clone(), admission))
            .collect::<BTreeMap<_, _>>();
        self.admissions.set(rows).map_err(|_| {
            error(
                "mcp_admission_rejected",
                "the live adapter's candidate seals are already immutable",
            )
        })
    }

    #[must_use]
    pub fn status(&self) -> Value {
        self.connection.lock().map_or_else(
            |_| json!({"mode": MCP_LOCAL_LIVE_EXECUTION, "status": "lock_poisoned"}),
            |connection| connection.status_json(),
        )
    }

    #[must_use]
    pub fn message_records(&self) -> Vec<McpLocalMessageRecord> {
        self.connection
            .lock()
            .map(|connection| connection.records.clone())
            .unwrap_or_default()
    }

    pub fn shutdown(&self) -> Result<Value, CompositionError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| error("mcp_connection_closed", "connection lock is poisoned"))?;
        connection.shutdown()
    }
}

impl Drop for McpLocalToolAdapter {
    fn drop(&mut self) {
        if let Ok(mut connection) = self.connection.lock() {
            if !connection.closed {
                let _ = connection.shutdown();
            }
        }
    }
}

impl ToolAdapter for McpLocalToolAdapter {
    fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    fn invoke(&self, request: &ToolRequest) -> ToolResult {
        let outcome = (|| -> Result<ToolResult, CompositionError> {
            let admissions = self.admissions.get().ok_or_else(|| {
                error(
                    "mcp_admission_rejected",
                    "tool invoked before candidate sealing",
                )
            })?;
            let admission = admissions.get(&request.tool).ok_or_else(|| {
                error(
                    "mcp_invocation_rejected",
                    "tool is outside the two fixed admissions",
                )
            })?;
            let arguments = arguments_for(admission, request)?;
            let mut connection = self
                .connection
                .lock()
                .map_err(|_| error("mcp_connection_closed", "connection lock is poisoned"))?;
            connection.call_tool(admission, request, &arguments)
        })();
        outcome.unwrap_or_else(|failure| ToolResult::Fault(live_fault(&failure)))
    }
}

/// A started, initialized and rediscovery-verified experiment. Registration is
/// explicit and all candidate seals are immutable before this value is returned.
pub struct McpLocalExperiment {
    pub adapter: Arc<McpLocalToolAdapter>,
    pub admissions: Vec<McpAdmission>,
}

impl McpLocalExperiment {
    /// Starts only the fixed verified binary, performs bounded initialization
    /// and discovery, then admits exactly the two fixed pure-data tools.
    pub fn connect_fixed(registry: &mut AdapterRegistry) -> Result<Self, CompositionError> {
        if active_local_mcp_processes() != 0 {
            return Err(error(
                "mcp_process_limit",
                "the single authorized local MCP server process is already active",
            ));
        }
        if registry
            .tool_identities()
            .any(|identity| identity.id == MCP_LOCAL_ADAPTER_ID)
        {
            return Err(error(
                "mcp_adapter_conflict",
                "a registry retains its original immutable MCP adapter; reconnect is refused",
            ));
        }
        let mut connection = McpLocalConnection::connect_fixed()?;
        let candidates = match connection.discover() {
            Ok(candidates) => candidates,
            Err(failure) => {
                connection.force_stop();
                return Err(failure);
            }
        };
        let connection = Arc::new(Mutex::new(connection));
        let adapter = Arc::new(McpLocalToolAdapter::new(
            &connection
                .lock()
                .map_err(|_| error("mcp_connection_closed", "connection lock is poisoned"))?
                .contract,
            Arc::clone(&connection),
            &candidates,
        ));
        // Build all definitions against a temporary registry first, so a failed
        // candidate cannot leave a partially admitted tool in the caller.
        let mut temporary = AdapterRegistry::new();
        let temporary_adapter: Arc<dyn ToolAdapter> = adapter.clone();
        temporary.register_tool(temporary_adapter)?;
        let mut admissions = Vec::new();
        for candidate in &candidates {
            let grant = McpToolGrant {
                implementation_id: MCP_LOCAL_ADAPTER_ID.to_owned(),
                implementation_version: MCP_LOCAL_ADAPTER_VERSION.to_owned(),
                required_capabilities: vec!["local_data_read".to_owned()],
                granted_capabilities: vec!["local_data_read".to_owned()],
                side_effect: SideEffectClass::Pure,
                host_binding: "in-process-worker".to_owned(),
                max_execution_ms: Some(MCP_LOCAL_CALL_TIMEOUT_MS),
            };
            admissions.push(admit_candidate(candidate, &grant, &temporary)?);
        }
        let registered_adapter: Arc<dyn ToolAdapter> = adapter.clone();
        registry.register_tool(registered_adapter)?;
        adapter.seal(admissions.clone())?;
        Ok(Self {
            adapter,
            admissions,
        })
    }

    pub fn shutdown(&self) -> Result<Value, CompositionError> {
        self.adapter.shutdown()
    }
}

// ---------------------------------------------------------------------------
// Fixed server implementation. Only the approved binary calls this entrypoint.
// ---------------------------------------------------------------------------

/// Mutable state of the single-threaded fixed server. It never stores tool text
/// after a request has been answered.
#[derive(Default)]
pub struct McpLocalServerState {
    initialized: bool,
    ready: bool,
    closing: bool,
    tool_calls: usize,
}

impl McpLocalServerState {
    #[must_use]
    pub fn tool_calls(&self) -> usize {
        self.tool_calls
    }

    #[must_use]
    pub fn is_closing(&self) -> bool {
        self.closing
    }
}

fn rpc_error(id: &Value, code: i64, message: &'static str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn exact_fields(object: &Map<String, Value>, fields: &[&str]) -> bool {
    object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field))
}

fn bounded_string(
    object: &Map<String, Value>,
    name: &str,
    maximum: usize,
) -> Result<(), &'static str> {
    match object.get(name) {
        Some(Value::String(value)) if !value.is_empty() && value.len() <= maximum => Ok(()),
        _ => Err("invalid bounded string parameter"),
    }
}

fn validate_server_arguments(name: &str, arguments: &Value) -> Result<(), &'static str> {
    let object = arguments
        .as_object()
        .ok_or("tool arguments must be an object")?;
    match name {
        "text_search" => {
            let legal: BTreeSet<&str> = ["text", "query", "ignore_case", "max_results"]
                .into_iter()
                .collect();
            if !object.keys().all(|key| legal.contains(key.as_str())) {
                return Err("unknown text_search parameter");
            }
            bounded_string(object, "text", 16_384)?;
            bounded_string(object, "query", 1024)?;
            if object
                .get("ignore_case")
                .is_some_and(|value| !value.is_boolean())
                || object
                    .get("max_results")
                    .is_some_and(|value| value.as_u64().is_none_or(|limit| limit > 16))
            {
                return Err("invalid text_search option");
            }
            Ok(())
        }
        "validate_compare" => {
            let legal: BTreeSet<&str> = ["left", "right", "parse_json", "expect_equal", "required"]
                .into_iter()
                .collect();
            if !object.keys().all(|key| legal.contains(key.as_str())) {
                return Err("unknown validate_compare parameter");
            }
            bounded_string(object, "left", 16_384)?;
            bounded_string(object, "right", 16_384)?;
            if object.contains_key("required") {
                bounded_string(object, "required", 4096)?;
            }
            if ["parse_json", "expect_equal"]
                .into_iter()
                .any(|key| object.get(key).is_some_and(|value| !value.is_boolean()))
            {
                return Err("invalid validate_compare option");
            }
            Ok(())
        }
        _ => Err("unknown fixed tool"),
    }
}

/// Handles one already size-bounded server message. The optional value is the
/// response; `notifications/initialized` deliberately returns none.
pub fn handle_fixed_server_message(
    state: &mut McpLocalServerState,
    message: &Value,
) -> Result<Option<Value>, CompositionError> {
    let object = message
        .as_object()
        .ok_or_else(|| error("mcp_protocol_rejected", "server request must be an object"))?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(error(
            "mcp_protocol_rejected",
            "server requires JSON-RPC 2.0",
        ));
    }
    let id = object.get("id").cloned().unwrap_or(Value::Null);
    if !id.is_null()
        && !matches!(&id, Value::String(value) if !value.is_empty() && value.len() <= 512)
    {
        return Err(error(
            "mcp_protocol_rejected",
            "server request id is invalid",
        ));
    }
    let method = object
        .get("method")
        .and_then(Value::as_str)
        .ok_or_else(|| error("mcp_protocol_rejected", "server method is missing"))?;
    match method {
        "initialize" => {
            if state.initialized
                || !exact_fields(object, &["jsonrpc", "id", "method", "params"])
                || id.is_null()
                || object.get("params")
                    != Some(&json!({
                        "protocolVersion": MCP_PROTOCOL_VERSION,
                        "capabilities": {},
                        "clientInfo": {"name": "af-round28-local-adapter", "version": "1.0.0"}
                    }))
            {
                return Err(error(
                    "mcp_protocol_rejected",
                    "initialize contract mismatch",
                ));
            }
            state.initialized = true;
            Ok(Some(json!({
                "jsonrpc": "2.0", "id": id,
                "result": {
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": MCP_LOCAL_SERVER_ID, "version": MCP_LOCAL_SERVER_VERSION}
                }
            })))
        }
        "notifications/initialized" => {
            if !state.initialized || state.ready || !exact_fields(object, &["jsonrpc", "method"]) {
                return Err(error(
                    "mcp_protocol_rejected",
                    "initialized notification mismatch",
                ));
            }
            state.ready = true;
            Ok(None)
        }
        "tools/list" => {
            if !state.ready
                || state.closing
                || !exact_fields(object, &["jsonrpc", "id", "method", "params"])
                || id.is_null()
                || object.get("params") != Some(&json!({}))
            {
                return Err(error(
                    "mcp_protocol_rejected",
                    "tools/list contract mismatch",
                ));
            }
            Ok(Some(json!({
                "jsonrpc": "2.0", "id": id,
                "result": {"tools": expected_tool_declarations()}
            })))
        }
        "tools/call" => {
            if !state.ready
                || state.closing
                || !exact_fields(object, &["jsonrpc", "id", "method", "params"])
                || id.is_null()
            {
                return Err(error(
                    "mcp_protocol_rejected",
                    "tools/call contract mismatch",
                ));
            }
            if state.tool_calls >= MCP_LOCAL_MAX_TOOL_CALLS {
                return Ok(Some(rpc_error(
                    &id,
                    -32001,
                    "local tool-call budget exhausted",
                )));
            }
            let params = object
                .get("params")
                .and_then(Value::as_object)
                .filter(|params| exact_fields(params, &["name", "arguments"]))
                .ok_or_else(|| error("mcp_protocol_rejected", "tools/call params mismatch"))?;
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| error("mcp_protocol_rejected", "tool name must be a string"))?;
            let arguments = params
                .get("arguments")
                .cloned()
                .ok_or_else(|| error("mcp_protocol_rejected", "tool arguments are missing"))?;
            state.tool_calls += 1;
            if let Err(message) = validate_server_arguments(name, &arguments) {
                return Ok(Some(rpc_error(&id, -32602, message)));
            }
            let mut arguments = arguments;
            if name == "text_search"
                && let Some(fields) = arguments.as_object_mut()
                && !fields.contains_key("max_results")
            {
                fields.insert("max_results".to_owned(), Value::from(16));
            }
            let result = match name {
                "text_search" => crate::local_data::text_search(&arguments),
                "validate_compare" => crate::local_data::validate_compare(&arguments),
                _ => unreachable!("argument validation closed the tool set"),
            };
            match result {
                Ok(value) => {
                    match crate::local_data::encode_local_output(&value) {
                        Ok(text) => Ok(Some(json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": {"content": [{"type": "text", "text": text}], "isError": false}
                        }))),
                        Err(failure) if failure.code() == "local_output_limit" => Ok(Some(
                            rpc_error(&id, -32002, "bounded data result exceeded 64 KiB"),
                        )),
                        Err(_) => Ok(Some(rpc_error(
                            &id,
                            -32602,
                            "bounded data encoding rejected input",
                        ))),
                    }
                }
                Err(failure) if failure.code() == "local_output_limit" => Ok(Some(rpc_error(
                    &id,
                    -32002,
                    "bounded data result exceeded 64 KiB",
                ))),
                Err(_) => Ok(Some(rpc_error(
                    &id,
                    -32602,
                    "bounded data processing rejected input",
                ))),
            }
        }
        "shutdown" => {
            if !state.ready
                || state.closing
                || !exact_fields(object, &["jsonrpc", "id", "method", "params"])
                || id.is_null()
                || object.get("params") != Some(&json!({}))
            {
                return Err(error("mcp_protocol_rejected", "shutdown contract mismatch"));
            }
            state.closing = true;
            Ok(Some(json!({
                "jsonrpc": "2.0", "id": id, "result": {"closed": true}
            })))
        }
        _ => Ok(Some(rpc_error(
            &id,
            -32601,
            "method is outside the fixed local MCP contract",
        ))),
    }
}

/// Encodes one response frame body. Oversized content degrades to a fixed,
/// null-id output-limit error, which is independently checked before writing.
pub fn encode_fixed_server_response(response: &Value) -> Result<Vec<u8>, CompositionError> {
    let mut encoded = serde_json::to_vec(response).map_err(|_| {
        error(
            "mcp_protocol_rejected",
            "server response is not serializable",
        )
    })?;
    if encoded.len().saturating_add(1) > MCP_LOCAL_MAX_MESSAGE_BYTES {
        let fallback_id = response
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 512)
            .map_or(Value::Null, |id| Value::String(id.to_owned()));
        let fallback = rpc_error(&fallback_id, -32002, "fixed MCP response exceeded 64 KiB");
        encoded = serde_json::to_vec(&fallback)
            .map_err(|_| error("mcp_protocol_rejected", "error encoding failed"))?;
        if encoded.len().saturating_add(1) > MCP_LOCAL_MAX_MESSAGE_BYTES {
            return Err(error(
                "mcp_message_limit",
                "fixed error response is oversized",
            ));
        }
    }
    Ok(encoded)
}

fn write_bounded_server_response(
    output: &mut impl Write,
    response: &Value,
) -> Result<(), CompositionError> {
    let encoded = encode_fixed_server_response(response)?;
    output
        .write_all(&encoded)
        .and_then(|()| output.write_all(b"\n"))
        .and_then(|()| output.flush())
        .map_err(|_| error("mcp_stdio_failed", "server stdout failed"))
}

/// Runs the fixed server on the process's own stdin/stdout. There is no listener,
/// HTTP framing, file access, ambient environment lookup or dynamic dispatch.
pub fn run_fixed_server_stdio() -> Result<(), CompositionError> {
    if std::env::args_os().len() != 1
        || std::env::current_dir().ok().as_ref() != Some(&workspace_root())
    {
        return Err(error(
            "mcp_server_launch_rejected",
            "fixed server requires no arguments and its admitted working directory",
        ));
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut input = stdin.lock();
    let mut output = stdout.lock();
    let mut state = McpLocalServerState::default();
    while !state.closing {
        let body = match read_bounded_line(&mut input) {
            Ok(body) => body,
            Err("mcp_stdio_failed") => break,
            Err(code) => return Err(error(code, "server input exceeds its fixed framing limit")),
        };
        let message: Value = serde_json::from_slice(&body)
            .map_err(|_| error("mcp_protocol_rejected", "server input is not valid JSON"))?;
        let response_id = message
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && id.len() <= 512)
            .map_or(Value::Null, |id| Value::String(id.to_owned()));
        let response = match handle_fixed_server_message(&mut state, &message) {
            Ok(response) => response,
            Err(failure) => Some(rpc_error(
                &response_id,
                -32600,
                if failure.code() == "mcp_protocol_rejected" {
                    "fixed MCP request rejected"
                } else {
                    "fixed MCP request failed"
                },
            )),
        };
        if let Some(response) = response {
            write_bounded_server_response(&mut output, &response)?;
        }
    }
    Ok(())
}

/// Process-local observation only; this is not a claim about other operating-
/// system users or a system-wide process sandbox.
#[must_use]
pub fn active_local_mcp_processes() -> usize {
    usize::from(MCP_LOCAL_PROCESS_ACTIVE.load(Ordering::Acquire))
}

/// Process-global attempted `tools/call` count. Reconnecting or creating a new
/// Studio session deliberately cannot reset the Owner's sixteen-call ceiling.
#[must_use]
pub fn local_mcp_tool_calls() -> usize {
    MCP_LOCAL_PROCESS_TOOL_CALLS.load(Ordering::Acquire)
}
