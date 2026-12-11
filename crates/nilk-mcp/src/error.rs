use std::fmt;

/// An error from the MCP client.
#[derive(Debug, Clone)]
pub enum McpError {
    /// A network or HTTP-level problem.
    Transport(String),
    /// The server returned a JSON-RPC error object.
    Protocol {
        code: i64,
        message: String,
        data: Option<serde_json::Value>,
    },
    /// A response could not be parsed.
    Parse(String),
    /// The request timed out.
    Timeout,
}

impl fmt::Display for McpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            McpError::Transport(e) => write!(f, "transport: {e}"),
            McpError::Protocol { code, message, .. } => {
                write!(f, "protocol error {code}: {message}")
            }
            McpError::Parse(e) => write!(f, "parse: {e}"),
            McpError::Timeout => write!(f, "request timed out"),
        }
    }
}

impl std::error::Error for McpError {}

impl From<reqwest::Error> for McpError {
    fn from(e: reqwest::Error) -> Self {
        McpError::Transport(e.to_string())
    }
}

impl From<serde_json::Error> for McpError {
    fn from(e: serde_json::Error) -> Self {
        McpError::Parse(e.to_string())
    }
}
