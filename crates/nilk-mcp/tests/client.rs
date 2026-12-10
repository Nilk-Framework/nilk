//! Integration tests for the MCP client (#109, #110, #111).
//!
//! A minimal in-process HTTP server speaks the Streamable HTTP MCP protocol
//! so the tests run without any external infrastructure.

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

// ---------------------------------------------------------------------------
// Minimal MCP test server

struct MockServer {
    port: u16,
}

impl MockServer {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let (reader, mut writer) = stream.split();
                    let mut reader = BufReader::new(reader);

                    // Consume the HTTP request headers.
                    let mut request_line = String::new();
                    reader.read_line(&mut request_line).await.ok();
                    // Skip remaining headers until blank line.
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).await.ok();
                        if header.trim().is_empty() {
                            break;
                        }
                    }

                    // For simplicity, dispatch by request body.
                    // Read Content-Length from earlier headers is tricky;
                    // just read until we have valid JSON.
                    let mut body = String::new();
                    // We use a small fixed read for the test JSON bodies.
                    let mut buf = [0u8; 4096];
                    let n = tokio::io::AsyncReadExt::read(
                        &mut reader,
                        &mut buf,
                    )
                    .await
                    .unwrap_or(0);
                    body.push_str(
                        &String::from_utf8_lossy(&buf[..n]),
                    );

                    let req: Value =
                        serde_json::from_str(body.trim()).unwrap_or(json!({}));
                    let method = req["method"].as_str().unwrap_or("");
                    let id = &req["id"];

                    let response = match method {
                        "initialize" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "protocolVersion": "2025-03-26",
                                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                                "serverInfo": { "name": "mock-server", "version": "0" }
                            }
                        }),
                        "notifications/initialized" => {
                            // No response for notifications.
                            let http = "HTTP/1.1 204 No Content\r\n\r\n";
                            writer.write_all(http.as_bytes()).await.ok();
                            return;
                        }
                        "tools/list" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "tools": [
                                    { "name": "greet", "description": "Say hello.", "inputSchema": { "type": "object", "properties": { "name": { "type": "string" } } } }
                                ]
                            }
                        }),
                        "tools/call" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": "Hello, world!" }],
                                "isError": false
                            }
                        }),
                        "resources/list" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "resources": [
                                    { "uri": "mcp://test/greeting", "name": "greeting" }
                                ]
                            }
                        }),
                        "resources/read" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "contents": [
                                    { "uri": "mcp://test/greeting", "text": "Hello from resource!" }
                                ]
                            }
                        }),
                        "prompts/list" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "prompts": [
                                    { "name": "hello", "description": "A greeting prompt." }
                                ]
                            }
                        }),
                        "prompts/get" => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "messages": [
                                    { "role": "user", "content": { "type": "text", "text": "Hello!" } }
                                ]
                            }
                        }),
                        _ => json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32601, "message": "Method not found" }
                        }),
                    };

                    let body = serde_json::to_string(&response).unwrap();
                    let http = format!(
                        "HTTP/1.1 200 OK\r\n\
                         Content-Type: application/json\r\n\
                         Content-Length: {}\r\n\
                         \r\n\
                         {}",
                        body.len(),
                        body
                    );
                    writer.write_all(http.as_bytes()).await.ok();
                });
            }
        });

        MockServer { port }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }
}

// ---------------------------------------------------------------------------
// Tests

#[tokio::test]
async fn connect_and_initialize() {
    let server = MockServer::start().await;
    let client = nilk_mcp::McpClient::connect(&server.url()).await;
    assert!(client.is_ok(), "connect failed: {:?}", client.err());
}

#[tokio::test]
async fn list_tools() {
    let server = MockServer::start().await;
    let client = nilk_mcp::McpClient::connect(&server.url())
        .await
        .expect("connect");
    let tools = client.list_tools().await.expect("list_tools");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "greet");
    assert!(
        tools[0].description.as_deref() == Some("Say hello."),
        "description mismatch: {:?}",
        tools[0].description
    );
}

#[tokio::test]
async fn call_tool() {
    let server = MockServer::start().await;
    let client = nilk_mcp::McpClient::connect(&server.url())
        .await
        .expect("connect");
    let result = client
        .call_tool("greet", json!({ "name": "World" }))
        .await
        .expect("call_tool");
    assert!(!result.is_error);
    assert_eq!(result.content[0].as_text(), Some("Hello, world!"));
}

#[tokio::test]
async fn list_and_read_resource() {
    let server = MockServer::start().await;
    let client = nilk_mcp::McpClient::connect(&server.url())
        .await
        .expect("connect");

    let resources = client.list_resources().await.expect("list_resources");
    assert_eq!(resources.len(), 1);
    assert_eq!(resources[0].uri, "mcp://test/greeting");

    let contents = client
        .read_resource("mcp://test/greeting")
        .await
        .expect("read_resource");
    assert_eq!(contents.len(), 1);
    if let nilk_mcp::ResourceContents::Text { text, .. } = &contents[0] {
        assert_eq!(text, "Hello from resource!");
    } else {
        panic!("expected text resource");
    }
}

#[tokio::test]
async fn list_and_get_prompt() {
    let server = MockServer::start().await;
    let client = nilk_mcp::McpClient::connect(&server.url())
        .await
        .expect("connect");

    let prompts = client.list_prompts().await.expect("list_prompts");
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].name, "hello");

    let result = client
        .get_prompt("hello", json!({}))
        .await
        .expect("get_prompt");
    assert_eq!(result.messages.len(), 1);
    assert_eq!(result.messages[0].role, "user");
    assert_eq!(
        result.messages[0].content.as_text(),
        Some("Hello!")
    );
}
