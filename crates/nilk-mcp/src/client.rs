//! McpClient: connect, initialize and call a Streamable HTTP MCP server
//! (#110, #111).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::error::McpError;
use crate::protocol::*;
use crate::transport::{Transport, pick_response};

/// A connected MCP client.
///
/// Create with [`McpClient::connect`] or [`McpClient::connect_with_token`].
/// All methods are async and can be called from a Nilk task.
#[derive(Clone)]
pub struct McpClient {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for McpClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpClient").finish_non_exhaustive()
    }
}

struct Inner {
    transport: Transport,
    initialized: AtomicBool,
    tools_changed_hooks: Mutex<Vec<Box<dyn Fn() + Send + Sync>>>,
}

impl McpClient {
    /// Connect to a Streamable HTTP MCP server and run `initialize`.
    pub async fn connect(url: &str) -> Result<Self, McpError> {
        Self::new(Transport::new(url)).await
    }

    /// Connect with an OAuth bearer token.
    pub async fn connect_with_token(url: &str, token: &str) -> Result<Self, McpError> {
        Self::new(Transport::new(url).with_bearer_token(token)).await
    }

    async fn new(transport: Transport) -> Result<Self, McpError> {
        let client = McpClient {
            inner: Arc::new(Inner {
                transport,
                initialized: AtomicBool::new(false),
                tools_changed_hooks: Mutex::new(Vec::new()),
            }),
        };
        client.initialize().await?;
        Ok(client)
    }

    // --- initialize ---------------------------------------------------------

    async fn initialize(&self) -> Result<(), McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(
            id,
            "initialize",
            Some(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                "clientInfo": { "name": "nilk-mcp", "version": env!("CARGO_PKG_VERSION") }
            })),
        );
        let responses = self.inner.transport.send(&req).await?;
        pick_response(responses, id)?;
        self.inner.initialized.store(true, Ordering::Relaxed);
        // Send the initialized notification (no response expected).
        self.inner
            .transport
            .notify("notifications/initialized", json!({}))
            .await;
        Ok(())
    }

    // --- tools (#110) -------------------------------------------------------

    /// List the server's tools.
    pub async fn list_tools(&self) -> Result<Vec<Tool>, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(id, "tools/list", Some(json!({})));
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        let tools: Vec<Tool> = serde_json::from_value(res["tools"].clone())?;
        Ok(tools)
    }

    /// Call a tool.
    pub async fn call_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<CallToolResult, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(
            id,
            "tools/call",
            Some(json!({ "name": name, "arguments": args })),
        );
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        Ok(serde_json::from_value(res)?)
    }

    // --- resources (#111) ---------------------------------------------------

    /// List the server's resources.
    pub async fn list_resources(&self) -> Result<Vec<Resource>, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(id, "resources/list", Some(json!({})));
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        let resources: Vec<Resource> = serde_json::from_value(res["resources"].clone())?;
        Ok(resources)
    }

    /// Read a resource by URI.
    pub async fn read_resource(&self, uri: &str) -> Result<Vec<ResourceContents>, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(id, "resources/read", Some(json!({ "uri": uri })));
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        let contents: Vec<ResourceContents> = serde_json::from_value(res["contents"].clone())?;
        Ok(contents)
    }

    // --- prompts (#111) -----------------------------------------------------

    /// List the server's prompts.
    pub async fn list_prompts(&self) -> Result<Vec<Prompt>, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(id, "prompts/list", Some(json!({})));
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        let prompts: Vec<Prompt> = serde_json::from_value(res["prompts"].clone())?;
        Ok(prompts)
    }

    /// Get a prompt with arguments.
    pub async fn get_prompt(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<GetPromptResult, McpError> {
        let id = self.inner.transport.next_id();
        let req = Request::new(
            id,
            "prompts/get",
            Some(json!({ "name": name, "arguments": args })),
        );
        let res = pick_response(self.inner.transport.send(&req).await?, id)?;
        Ok(serde_json::from_value(res)?)
    }

    // --- change notifications -----------------------------------------------

    /// Register a callback for `notifications/tools/list_changed`.
    pub fn on_tools_changed(&self, f: impl Fn() + Send + Sync + 'static) {
        self.inner
            .tools_changed_hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Box::new(f));
    }

    /// Drive incoming notifications from a background task.  Call this once
    /// after connecting if you need live tool-list updates.
    pub fn fire_tools_changed(&self) {
        for hook in &*self
            .inner
            .tools_changed_hooks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
        {
            hook();
        }
    }
}
