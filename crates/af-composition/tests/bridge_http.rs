//! Loopback HTTP bridge safeguards and session routing.
//!
//! Drives the actual `af-bridge` binary over raw `TcpStream` HTTP/1.1 (no
//! external crate): token auth, origin checks, body caps, path allowlist,
//! session dispatch and explicit shutdown.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

const BRIDGE_BIN: &str = env!("CARGO_BIN_EXE_af-bridge");
const TOKEN: &str = "test-secret-token";

struct Bridge {
    child: Child,
    port: u16,
}

impl Bridge {
    fn start() -> Self {
        let mut child = Command::new(BRIDGE_BIN)
            .args(["--port", "0", "--token", TOKEN])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn af-bridge");
        let stdout = child.stdout.take().expect("stdout");
        let mut reader = std::io::BufReader::new(stdout);
        let mut ready = String::new();
        while ready.trim().is_empty() {
            use std::io::BufRead;
            reader.read_line(&mut ready).expect("ready line");
        }
        let port = ready
            .trim()
            .strip_prefix("bridge_ready=http://127.0.0.1:")
            .expect("ready handshake")
            .parse()
            .expect("port");
        Self { child, port }
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        extra_headers: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nContent-Length: {}\r\n",
            self.port,
            body.len()
        );
        for (key, value) in extra_headers {
            request.push_str(key);
            request.push_str(": ");
            request.push_str(value);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).expect("write headers");
        stream.write_all(body).expect("write body");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).expect("read response");
        let text = String::from_utf8_lossy(&raw);
        let status = text
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or(0);
        let body = text
            .split_once("\r\n\r\n")
            .map_or("", |(_, body)| body)
            .to_owned();
        (status, body)
    }

    #[allow(clippy::needless_pass_by_value)]
    fn session(&self, envelope: Value) -> Value {
        let (status, body) = self.request(
            "POST",
            "/api/session",
            &[
                ("Authorization", &format!("Bearer {TOKEN}")),
                ("Content-Type", "application/json"),
            ],
            envelope.to_string().as_bytes(),
        );
        assert_eq!(status, 200, "bridge rejected: {body}");
        serde_json::from_str(&body).expect("json response")
    }

    fn shutdown(mut self) {
        let (status, _) = self.request("POST", "/api/shutdown", &[("X-Session-Token", TOKEN)], &[]);
        assert_eq!(status, 200);
        let exit = self
            .child
            .wait_timeout(Duration::from_secs(5))
            .expect("wait");
        assert!(exit.is_some(), "bridge should exit on shutdown");
    }
}

trait WaitTimeout {
    fn wait_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>>;
}

impl WaitTimeout for Child {
    fn wait_timeout(
        &mut self,
        timeout: Duration,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        let started = std::time::Instant::now();
        loop {
            match self.try_wait()? {
                Some(status) => return Ok(Some(status)),
                None if started.elapsed() >= timeout => return Ok(None),
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

#[test]
fn token_origin_path_and_size_guards_all_enforce() {
    let bridge = Bridge::start();

    // Missing token.
    let (status, _) = bridge.request("GET", "/api/health", &[], &[]);
    assert_eq!(status, 401);
    // Wrong token.
    let (status, _) = bridge.request("GET", "/api/health", &[("X-Session-Token", "wrong")], &[]);
    assert_eq!(status, 401);
    // Correct token.
    let (status, body) = bridge.request("GET", "/api/health", &[("X-Session-Token", TOKEN)], &[]);
    assert_eq!(status, 200);
    assert!(body.contains("loopback"));

    // Browser Origin enforcement.
    let (status, _) = bridge.request(
        "GET",
        "/api/health",
        &[
            ("X-Session-Token", TOKEN),
            ("Origin", "http://evil.example.test"),
        ],
        &[],
    );
    assert_eq!(status, 403);
    let (status, _) = bridge.request(
        "GET",
        "/api/health",
        &[
            ("X-Session-Token", TOKEN),
            ("Origin", &format!("http://127.0.0.1:{}", bridge.port)),
        ],
        &[],
    );
    assert_eq!(status, 200);

    // Path allowlist and method guard.
    let (status, _) = bridge.request("GET", "/etc/passwd", &[("X-Session-Token", TOKEN)], &[]);
    assert_eq!(status, 404);
    let (status, _) = bridge.request("DELETE", "/api/session", &[("X-Session-Token", TOKEN)], &[]);
    assert_eq!(status, 405);

    // Body cap: the server rejects the declared length and may reset the
    // socket while the oversized body is still being written, so tolerate a
    // write error and read whatever response arrived first.
    let oversized = vec![b'x'; 1024 * 1024 + 1];
    let mut stream = TcpStream::connect(("127.0.0.1", bridge.port)).expect("connect");
    let headers = format!(
        "POST /api/session HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nContent-Length: {}\r\nX-Session-Token: {TOKEN}\r\n\r\n",
        bridge.port,
        oversized.len()
    );
    stream.write_all(headers.as_bytes()).expect("write headers");
    let _ = stream.write_all(&oversized);
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok());
    assert_eq!(status, Some(413), "expected 413, got: {text}");

    // Malformed JSON is a 400, not a process failure.
    let (status, _) = bridge.request(
        "POST",
        "/api/session",
        &[
            ("X-Session-Token", TOKEN),
            ("Content-Type", "application/json"),
        ],
        b"{not json",
    );
    assert_eq!(status, 400);

    bridge.shutdown();
}

#[test]
fn bridge_routes_the_full_session_protocol() {
    let bridge = Bridge::start();
    let document = json!({
        "format": "agentflow.workflow.experimental",
        "format_version": 1,
        "name": "bridge-run",
        "root": "echo",
        "nodes": [
            {"id": "topic", "kind": "input", "name": "topic"},
            {"id": "echo", "kind": "tool", "component": "echo-tool"},
            {"id": "summary", "kind": "output", "name": "summary"}
        ],
        "edges": [
            {"from": "topic", "from_port": "out", "to": "echo", "to_port": "in"},
            {"from": "echo", "from_port": "out", "to": "summary", "to_port": "in"}
        ],
        "components": [
            {"name": "echo-tool", "version": "sim-1", "role": "tool",
             "behavior": "echo", "assembly_pin": "experimental-sim/echo-tool@sim-1",
             "support": "simulated"}
        ]
    });

    let created = bridge.session(json!({
        "request_id": "c", "op": "session.create",
        "params": {"session_id": "http-session"}
    }));
    assert_eq!(created["ok"], json!(true));

    let prepared = bridge.session(json!({
        "request_id": "p", "op": "run.prepare",
        "params": {
            "session_id": "http-session",
            "document": document,
            "inputs": {"topic": "tide"},
            "run_id": "http-run",
        }
    }));
    assert_eq!(prepared["ok"], json!(true), "{prepared}");
    assert_eq!(prepared["data"]["status"], json!("prepared"));

    let started = bridge.session(json!({
        "request_id": "s", "op": "run.start",
        "params": {"session_id": "http-session", "run_id": "http-run"}
    }));
    assert_eq!(started["data"]["terminal"], json!("succeeded"));

    let replay = bridge.session(json!({
        "request_id": "r", "op": "run.replay_existing",
        "params": {"session_id": "http-session", "run_id": "http-run"}
    }));
    assert_eq!(replay["ok"], json!(true), "{replay}");
    assert_eq!(replay["data"]["handler_calls"], json!(0));
    assert_eq!(replay["data"]["matches"], json!(true));

    let budget = bridge.session(json!({
        "request_id": "b", "op": "run.budget",
        "params": {"session_id": "http-session", "run_id": "http-run"}
    }));
    assert_eq!(budget["ok"], json!(true));
    assert_eq!(budget["data"]["observation"]["tool_calls"], json!(1));

    bridge.shutdown();
}

#[test]
fn bridge_refuses_non_loopback_bind_targets_indirectly_via_loopback_only() {
    // The binary hardcodes 127.0.0.1; assert a second instance on the same
    // port reports the stable bind failure rather than succeeding.
    let first = Bridge::start();
    let conflict = Command::new(BRIDGE_BIN)
        .args(["--port", &first.port.to_string(), "--token", TOKEN])
        .output()
        .expect("spawn conflicting bridge");
    assert!(!conflict.status.success());
    let stderr = String::from_utf8_lossy(&conflict.stderr);
    assert!(stderr.contains("bridge_bind_failed"), "{stderr}");
    first.shutdown();
}
