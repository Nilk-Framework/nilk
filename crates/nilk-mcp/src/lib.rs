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

pub mod error;
pub mod protocol;
mod transport;
mod client;

pub use client::McpClient;
pub use error::McpError;
pub use protocol::{
    CallToolResult, Content, GetPromptResult, Prompt, PromptArgument,
    PromptMessage, Resource, ResourceContents, Tool, PROTOCOL_VERSION,
};
