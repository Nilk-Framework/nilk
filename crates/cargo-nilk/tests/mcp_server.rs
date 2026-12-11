//! Integration tests for `cargo nilk mcp` (#106).
//!
//! Starts the MCP server as a subprocess, drives it with raw JSON-RPC over
//! stdio (newline-delimited, as the MCP spec requires), and checks:
//!
//! - `initialize` completes and declares tool + resource capabilities
//! - `tools/list` returns all expected tool names
//! - `resources/list` returns at least one `nilk://docs/` resource
//! - `tools/call new_app` creates a project in a temp directory
//!
//! These tests run without a device, so they pass in CI.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

/// A live `cargo nilk mcp` process.
struct McpProc {
    child: Child,
    reader: BufReader<std::process::ChildStdout>,
    writer: std::process::ChildStdin,
    next_id: u64,
}

impl McpProc {
    fn start(cwd: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cargo-nilk"))
            .args(["nilk", "mcp"])
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Keep server diagnostics out of test output.
            .stderr(Stdio::null())
            .spawn()
            .expect("failed to start cargo-nilk mcp");
        let stdout = child.stdout.take().unwrap();
        let stdin = child.stdin.take().unwrap();
        McpProc {
            child,
            reader: BufReader::new(stdout),
            writer: stdin,
            next_id: 1,
        }
    }

    fn send(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.next_id;
        self.next_id += 1;
        let req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        writeln!(self.writer, "{req}").expect("write to mcp stdin");
        self.read_response(id)
    }

    /// Read lines until one has the matching id (skips notifications).
    fn read_response(&mut self, id: u64) -> serde_json::Value {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for response id={id}"
            );
            let mut line = String::new();
            self.reader
                .read_line(&mut line)
                .expect("read from mcp stdout");
            if line.trim().is_empty() {
                continue;
            }
            let v: serde_json::Value = serde_json::from_str(line.trim())
                .unwrap_or_else(|e| panic!("bad JSON from server: {e}\nline: {line}"));
            if v.get("id") == Some(&serde_json::json!(id)) {
                return v;
            }
            // Notification — keep reading.
        }
    }
}

impl Drop for McpProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A temporary directory the server can write inside.
fn temp_cwd() -> tempfile::TempDir {
    tempfile::tempdir().expect("tempdir")
}

#[test]
fn initialize_declares_capabilities() {
    let dir = temp_cwd();
    let mut mcp = McpProc::start(dir.path());

    let resp = mcp.send(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "nilk-ci-test", "version": "0" }
        }),
    );

    assert!(resp.get("error").is_none(), "initialize error: {resp}");
    let caps = &resp["result"]["capabilities"];
    assert!(
        caps.get("tools").is_some(),
        "tools capability missing: {caps}"
    );
    assert!(
        caps.get("resources").is_some(),
        "resources capability missing: {caps}"
    );
}

#[test]
fn tools_list_contains_expected_tools() {
    let dir = temp_cwd();
    let mut mcp = McpProc::start(dir.path());
    // initialize first
    mcp.send(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "nilk-ci-test", "version": "0" }
        }),
    );

    let resp = mcp.send("tools/list", serde_json::json!({}));
    assert!(resp.get("error").is_none(), "tools/list error: {resp}");

    let names: Vec<&str> = resp["result"]["tools"]
        .as_array()
        .expect("tools is array")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();

    for expected in &[
        "new_app",
        "doctor",
        "devices",
        "build",
        "run",
        "logs",
        "run_tests",
        "search_docs",
        "widget_tree",
        "screenshot",
        "hot_reload",
        "restart",
    ] {
        assert!(
            names.contains(expected),
            "tool {expected:?} missing from tools/list; got: {names:?}"
        );
    }
}

#[test]
fn resources_list_includes_docs() {
    let dir = temp_cwd();
    let mut mcp = McpProc::start(dir.path());
    mcp.send(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "nilk-ci-test", "version": "0" }
        }),
    );

    let resp = mcp.send("resources/list", serde_json::json!({}));
    assert!(resp.get("error").is_none(), "resources/list error: {resp}");

    let uris: Vec<&str> = resp["result"]["resources"]
        .as_array()
        .expect("resources is array")
        .iter()
        .filter_map(|r| r["uri"].as_str())
        .collect();

    assert!(
        uris.iter().any(|u| u.starts_with("nilk://docs/")),
        "no nilk://docs/ resources found; got: {uris:?}"
    );
}

#[test]
fn new_app_tool_creates_project() {
    let dir = temp_cwd();
    let mut mcp = McpProc::start(dir.path());
    mcp.send(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "nilk-ci-test", "version": "0" }
        }),
    );

    let resp = mcp.send(
        "tools/call",
        serde_json::json!({
            "name": "new_app",
            "arguments": { "path": "my-app", "name": "My App", "id": "com.example.myapp" }
        }),
    );
    assert!(resp.get("error").is_none(), "tools/call error: {resp}");

    let content = resp["result"]["content"][0]["text"].as_str().unwrap_or("");
    assert!(
        !content.starts_with("error:"),
        "new_app returned error: {content}"
    );

    assert!(
        dir.path().join("my-app/Nilk.toml").is_file(),
        "Nilk.toml not created"
    );
    assert!(
        dir.path().join("my-app/src/lib.rs").is_file(),
        "src/lib.rs not created"
    );
}

#[test]
fn tools_schema_has_descriptions() {
    let dir = temp_cwd();
    let mut mcp = McpProc::start(dir.path());
    mcp.send(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "nilk-ci-test", "version": "0" }
        }),
    );

    let resp = mcp.send("tools/list", serde_json::json!({}));
    let tools = resp["result"]["tools"].as_array().expect("tools is array");

    for tool in tools {
        let name = tool["name"].as_str().unwrap_or("?");
        assert!(
            tool.get("description")
                .and_then(|d| d.as_str())
                .map(|d| !d.is_empty())
                .unwrap_or(false),
            "tool {name:?} has no description"
        );
    }
}
