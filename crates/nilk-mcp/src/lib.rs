//! MCP client for Nilk apps.
//!
//! Connect to any MCP server that speaks Streamable HTTP, list its tools,
//! call them, and read its resources and prompts.
//!
//! ```ignore
//! let client = McpClient::connect("https://mcp.example.com/mcp").await?;
//! let tools  = client.list_tools().await?;
//! let result = client.call_tool("greet", json!({ "name": "Alice" })).await?;
//! println!("{}", result.content[0].as_text().unwrap_or(""));
//! ```

mod client;
pub mod error;
#[cfg(feature = "hooks")]
pub mod hooks;
pub mod oauth;
#[cfg(feature = "oauth")]
pub mod oauth_browser;
pub mod protocol;
#[cfg(feature = "secure-storage")]
pub mod token_store;
mod transport;

pub use client::McpClient;
pub use error::McpError;
pub use protocol::{
    CallToolResult, Content, GetPromptResult, PROTOCOL_VERSION, Prompt, PromptArgument,
    PromptMessage, Resource, ResourceContents, Tool,
};
