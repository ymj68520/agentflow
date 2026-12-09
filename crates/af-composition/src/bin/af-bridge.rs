//! Experimental, loopback-only HTTP bridge for the visual workbench.
//!
//! # Safeguards (all enforced, no external dependencies)
//!
//! * binds `127.0.0.1` only — a non-loopback bind is refused;
//! * unprivileged user process; no background work until an explicit Round28
//!   fixed-MCP operation, which owns at most one verified child and one stdio
//!   I/O thread under AF-R28-MCP-GRANT-001;
//! * API requests carry a bearer token matched against `--token`;
//! * the token is not written into the URL, static files, or request logs;
//! * browser `Origin` headers must be a loopback same-port origin;
//! * request bodies are capped at [`MAX_BODY_BYTES`] (1 MiB);
//! * accepted sockets time out;
//! * `--studio` serves a fixed allowlist of editor assets from this binary's
//!   crate editor directory, never an arbitrary path;
//! * shutdown is explicit, and a bind conflict exits with a stable message.
//!
//! This bridge serves the same [`af_composition::SessionManager`] as the
//! stdio binary. It never runs arbitrary commands or dials external networks.
//! The sole process exception is the explicit, path- and digest-pinned Round28
//! local MCP server, started directly without a shell and with an empty env.

use af_composition::SessionManager;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const MAX_BODY_BYTES: usize = 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
/// The editor asset root of THIS process. An installed package serves the
/// assets shipped beside its package manifest; a dev build keeps the
/// crate-relative path. The served file set stays the fixed allowlist either
/// way — installation never widens what may be read.
fn editor_root() -> PathBuf {
    if af_composition::durable_takeover::installed_package_mode()
        && let Ok(root) = af_composition::durable_takeover::installed_package_root()
    {
        return root.join("editor");
    }
    // Dev build: crate-relative directory from the current working
    // directory (cargo test and dev launch recipes run from the package
    // dir). No build-host absolute path is baked into the binary.
    PathBuf::from("editor")
}

/// Files the studio may serve. Test scripts and anything outside this list
/// are not part of the product surface.
const STUDIO_FILES: &[&str] = &[
    "index.html",
    "styles.css",
    "product.css",
    "product.js",
    "app-a-research.project.json",
    "app-b-team.project.json",
    "app-c-persistent-agent.project.json",
    "app-dfir-final.project.json",
    "app.js",
    "agents.js",
    "assets.js",
    "modules.js",
    "skills.js",
    "orchestration.js",
    "scratch.js",
    "settings.js",
    "snapshots.js",
    "timeline.js",
    "harness_graph.js",
    "studio.js",
    "context_workbench.js",
    "adapter_ecosystem.js",
    "provider_workbench.js",
    "tool_workbench.js",
    "durable_view.js",
    "recovery_view.js",
];

struct Bridge {
    token: String,
    port: u16,
    manager: SessionManager,
    studio: bool,
}

fn main() -> ExitCode {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut port: u16 = 0;
    let mut token = None;
    let mut studio = false;
    let mut projects: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--port" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("missing value after --port");
                    return ExitCode::from(2);
                };
                port = if let Ok(port) = value.parse() {
                    port
                } else {
                    eprintln!("--port must be a u16");
                    return ExitCode::from(2);
                };
            }
            "--token" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("missing value after --token");
                    return ExitCode::from(2);
                };
                if value.is_empty() {
                    eprintln!("--token must not be empty");
                    return ExitCode::from(2);
                }
                token = Some(value.clone());
            }
            "--studio" => studio = true,
            "--projects" => {
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("missing value after --projects");
                    return ExitCode::from(2);
                };
                if value.is_empty() || value.contains('\0') {
                    eprintln!("--projects must be a local directory path");
                    return ExitCode::from(2);
                }
                projects = Some(value.clone());
            }
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    let Some(token) = token else {
        eprintln!("af-bridge requires --token <secret>");
        eprintln!("pass the token with --token; it is not echoed and must not be put in a URL");
        return ExitCode::from(2);
    };
    if studio && !studio_root_ready() {
        eprintln!("studio_assets_missing: {}", editor_root().display());
        return ExitCode::from(2);
    }

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            if error.kind() == std::io::ErrorKind::AddrInUse {
                eprintln!("bridge_bind_failed: port_conflict: {error}");
            } else {
                eprintln!("bridge_bind_failed: {error}");
            }
            return ExitCode::from(2);
        }
    };
    listener.set_nonblocking(false).expect("blocking listener");
    let Ok(actual_port) = listener.local_addr().map(|addr| addr.port()) else {
        eprintln!("bridge_bind_failed: no local port");
        return ExitCode::from(2);
    };
    println!("bridge_ready=http://127.0.0.1:{actual_port}");
    if af_composition::durable_takeover::installed_package_mode() {
        // Installed package: identify the exact delivered build the user is
        // running. The manifest is read-only context, never an execution
        // input.
        if let Ok(root) = af_composition::durable_takeover::installed_package_root()
            && let Ok(text) = std::fs::read_to_string(
                root.join(af_composition::durable_takeover::PACKAGE_MANIFEST_LEAF),
            )
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
            && let Some(version) = value["package_version"].as_str()
        {
            println!("package_version={version}");
            println!("data_root_mode=fixed_user_data_directory");
        }
    }
    if studio {
        println!("studio_url=http://127.0.0.1:{actual_port}/");
    }
    println!("health=/api/health");
    println!("shutdown=POST /api/shutdown");
    println!("token_delivery=operator_supplied");
    let _ = std::io::stdout().flush();

    let mut manager = match SessionManager::load() {
        Ok(manager) => manager,
        Err(error) => {
            eprintln!("session manager failed to load: {error}");
            return ExitCode::from(1);
        }
    };
    if let Some(projects) = projects {
        if let Err(error) = std::fs::create_dir_all(&projects) {
            eprintln!("studio_projects_unusable: {error}");
            return ExitCode::from(2);
        }
        if let Err(error) = manager.set_project_root(&projects) {
            eprintln!("studio_projects_unusable: {error}");
            return ExitCode::from(2);
        }
    }
    let mut bridge = Bridge {
        token,
        port: actual_port,
        manager,
        studio,
    };
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
                if bridge.handle(stream) {
                    break;
                }
            }
            Err(error) => eprintln!("bridge_accept_failed: {error}"),
        }
    }
    bridge.manager.shutdown();
    // Round38: hand the supervising launcher the collaboration exit facts
    // (installed package mode only). The manifest carries no authority: the
    // launcher records receipts only after REALLY reaping this process and
    // re-verifying every fact against the disk store.
    if af_composition::durable_takeover::installed_package_mode()
        && let Ok(data_root) = af_composition::durable_takeover::user_data_root_path()
    {
        let manifest = serde_json::json!({
            "schema": "agentflow.r38.shutdown-manifest.experimental",
            "version": 1,
            "bridge_pid": std::process::id(),
            "facts": bridge.manager.collab_supervision_manifest(),
        });
        let host_dir = data_root.join("host");
        let _ = std::fs::create_dir_all(&host_dir);
        let staging = host_dir.join("shutdown-manifest.staging");
        if let Ok(mut file) = std::fs::File::create(&staging) {
            use std::io::Write as _;
            if file.write_all(manifest.to_string().as_bytes()).is_ok() {
                let _ = std::fs::rename(&staging, host_dir.join("shutdown-manifest.json"));
            }
        }
    }
    ExitCode::SUCCESS
}

fn studio_root_ready() -> bool {
    editor_root().join("index.html").is_file()
}

impl Bridge {
    /// Handles one connection. Returns true when the client requested shutdown.
    fn handle(&mut self, mut stream: TcpStream) -> bool {
        let request = match read_request(&mut stream) {
            Ok(request) => request,
            Err(status) => {
                respond(stream, status, "application/json", "bad request");
                return false;
            }
        };
        let path = request.path.split(['?', '#']).next().unwrap_or("/");
        if self.studio && request.method == "GET" && is_studio_path(path) {
            if !request.origin_allowed(self.port) {
                respond(stream, 403, "application/json", "forbidden origin");
                return false;
            }
            return serve_studio(stream, path);
        }
        if !request.token_matches(&self.token) {
            respond(stream, 401, "application/json", "unauthorized");
            return false;
        }
        if !request.origin_allowed(self.port) {
            respond(stream, 403, "application/json", "forbidden origin");
            return false;
        }
        match (request.method.as_str(), path) {
            ("GET", "/api/health") => {
                let body = if self.studio {
                    r#"{"status":"ok","scope":"loopback","studio":true}"#
                } else {
                    r#"{"status":"ok","scope":"loopback"}"#
                };
                respond(stream, 200, "application/json", body);
                false
            }
            ("POST", "/api/session") => {
                let envelope: serde_json::Value = match serde_json::from_slice(&request.body) {
                    Ok(envelope) => envelope,
                    Err(error) => {
                        respond(
                            stream,
                            400,
                            "application/json",
                            &format!("json rejected: {error}"),
                        );
                        return false;
                    }
                };
                let response = self.manager.dispatch(&envelope);
                let body = serde_json::to_string(&response).expect("response serializes");
                respond(stream, 200, "application/json", &body);
                false
            }
            ("POST", "/api/shutdown") => {
                respond(stream, 200, "application/json", r#"{"closing":true}"#);
                true
            }
            (_, "/api/health" | "/api/session" | "/api/shutdown") => {
                respond(stream, 405, "application/json", "method not allowed");
                false
            }
            _ => {
                respond(stream, 404, "application/json", "not found");
                false
            }
        }
    }
}

fn is_studio_path(path: &str) -> bool {
    path == "/" || studio_file(path).is_some()
}

fn studio_file(path: &str) -> Option<&'static str> {
    let name = path.trim_start_matches('/');
    if name.is_empty() {
        return Some("index.html");
    }
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return None;
    }
    STUDIO_FILES.iter().copied().find(|file| *file == name)
}

fn serve_studio(stream: TcpStream, path: &str) -> bool {
    let Some(name) = studio_file(path) else {
        respond(stream, 404, "application/json", "not found");
        return false;
    };
    let file = editor_root().join(name);
    let Ok(bytes) = std::fs::read(&file) else {
        respond(stream, 404, "application/json", "not found");
        return false;
    };
    let content_type = match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        _ => "application/octet-stream",
    };
    respond_bytes(stream, 200, content_type, &bytes);
    false
}

struct RawRequest {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RawRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn token_matches(&self, expected: &str) -> bool {
        let direct = self
            .header("x-session-token")
            .is_some_and(|token| constant_time_equal(token.as_bytes(), expected.as_bytes()));
        let bearer = self
            .header("authorization")
            .and_then(|value| value.strip_prefix("Bearer "))
            .is_some_and(|token| constant_time_equal(token.as_bytes(), expected.as_bytes()));
        direct || bearer
    }

    fn origin_allowed(&self, port: u16) -> bool {
        let Some(origin) = self.header("origin") else {
            // Non-browser clients and top-level navigation send no Origin.
            return true;
        };
        let allowed = [
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ];
        allowed.iter().any(|value| value == origin)
    }
}

fn read_request(stream: &mut TcpStream) -> Result<RawRequest, u16> {
    let mut header_buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        if header_buf.len() > MAX_HEADER_BYTES {
            return Err(413);
        }
        let read = stream.read(&mut byte).map_err(|_| 400u16)?;
        if read == 0 {
            return Err(400);
        }
        header_buf.push(byte[0]);
        if header_buf.len() >= 4 && &header_buf[header_buf.len() - 4..] == b"\r\n\r\n" {
            break;
        }
    }
    let text = String::from_utf8(header_buf).map_err(|_| 400u16)?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().ok_or(400u16)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or(400u16)?.to_owned();
    let path = parts.next().ok_or(400u16)?.to_owned();
    if parts.next().is_none() {
        return Err(400);
    }
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            return Err(400);
        };
        let value = value.trim().to_owned();
        if key.eq_ignore_ascii_case("content-length") {
            content_length = value.parse().map_err(|_| 400u16)?;
            if content_length > MAX_BODY_BYTES {
                return Err(413);
            }
        }
        headers.push((key.to_owned(), value));
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        stream.read_exact(&mut body).map_err(|_| 400u16)?;
    }
    Ok(RawRequest {
        method,
        path,
        headers,
        body,
    })
}

fn respond(stream: TcpStream, status: u16, content_type: &str, body: &str) {
    respond_bytes(stream, status, content_type, body.as_bytes());
}

fn respond_bytes(mut stream: TcpStream, status: u16, content_type: &str, body: &[u8]) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

/// Length-equality first so the comparison leaks no prefix information.
fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}
