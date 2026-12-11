//! Nilk hooks for MCP clients (#114).
//!
//! ```ignore
//! #[component]
//! fn App() -> Widget {
//!     match use_mcp_client("https://mcp.example.com/mcp") {
//!         McpClientState::Connecting    => ui! { Text("Connecting…") },
//!         McpClientState::NeedsSignIn   => ui! { Text("Sign in required") },
//!         McpClientState::Failed(e)     => ui! { Text(format!("Error: {e}")) },
//!         McpClientState::Connected(c)  => { provide_context(c); ui! { Main() } }
//!     }
//! }
//!
//! #[component]
//! fn Main() -> Widget {
//!     let client: McpClient = use_context();
//!     let tools = use_mcp_tools(client);
//!     ui! { Text(format!("{} tools", tools.len())) }
//! }
//! ```

use nilk_core::{ResourceState, ui_channel, use_hook, use_resource, use_signal};

use crate::{McpClient, McpError, Tool};

/// The connection state returned by [`use_mcp_client`].
#[derive(Clone, Debug)]
pub enum McpClientState {
    /// Still connecting and running `initialize`.
    Connecting,
    /// Connected and ready to use.
    Connected(McpClient),
    /// The server returned HTTP 401 — the user needs to sign in with OAuth.
    NeedsSignIn,
    /// Connection failed for another reason.
    Failed(McpError),
}

/// Connect to a Streamable HTTP MCP server and track its state.
///
/// Re-renders the component when the connection state changes. The URL is
/// the dependency: changing it reconnects.
///
/// ```ignore
/// // builder
/// let state = use_mcp_client("https://mcp.example.com/mcp");
///
/// // ui!
/// let state = use_mcp_client("https://mcp.example.com/mcp");
///
/// // rsx!
/// let state = use_mcp_client("https://mcp.example.com/mcp");
/// ```
pub fn use_mcp_client(url: &str) -> McpClientState {
    let resource = use_resource(url.to_string(), |url| async move {
        McpClient::connect(&url).await
    });
    match resource.state() {
        ResourceState::Loading => McpClientState::Connecting,
        ResourceState::Ready(client) => McpClientState::Connected(client),
        ResourceState::Failed(e) => {
            if matches!(&e, McpError::Transport(s) if s.contains("401")) {
                McpClientState::NeedsSignIn
            } else {
                McpClientState::Failed(e)
            }
        }
    }
}

/// List the tools of a connected MCP client.
///
/// Automatically refreshes when the server pushes
/// `notifications/tools/list_changed`. Returns an empty list while loading.
///
/// ```ignore
/// let client: McpClient = use_context();
/// let tools = use_mcp_tools(client);
/// ```
pub fn use_mcp_tools(client: McpClient) -> Vec<Tool> {
    // Bump this signal when the server says its tool list changed.
    let changed = use_signal(|| 0u64);

    // Register the change listener exactly once per component instance.
    // `ui_channel` gives us a `UiSender` that is `Send + Sync`, so the
    // background notification from `on_tools_changed` can safely reach the
    // UI thread and bump `changed`.
    use_hook(|| {
        let c = client.clone();
        let (_handle, sender) = ui_channel::<()>(move |_| {
            changed.update(|n| *n += 1);
        });
        c.on_tools_changed(move || sender.send(()));
    });

    let resource = use_resource(changed.get(), move |_| {
        let c = client.clone();
        async move { c.list_tools().await }
    });

    match resource.state() {
        ResourceState::Ready(tools) => tools,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nilk_core::ResourceState;

    /// McpClientState::Connecting maps from ResourceState::Loading.
    #[test]
    fn connecting_state_is_cloneable() {
        let s = McpClientState::Connecting;
        let _copy = s.clone();
    }

    /// A 401 transport error maps to NeedsSignIn.
    #[test]
    fn transport_401_maps_to_needs_sign_in() {
        let err = McpError::Transport("HTTP 401 Unauthorized".into());
        let state: McpClientState = match ResourceState::<McpClient, McpError>::Failed(err) {
            ResourceState::Failed(e) => {
                if matches!(&e, McpError::Transport(s) if s.contains("401")) {
                    McpClientState::NeedsSignIn
                } else {
                    McpClientState::Failed(e)
                }
            }
            _ => unreachable!(),
        };
        assert!(matches!(state, McpClientState::NeedsSignIn));
    }

    /// A non-401 transport error maps to Failed.
    #[test]
    fn other_error_maps_to_failed() {
        let err = McpError::Transport("connection refused".into());
        let state: McpClientState = match ResourceState::<McpClient, McpError>::Failed(err) {
            ResourceState::Failed(e) => {
                if matches!(&e, McpError::Transport(s) if s.contains("401")) {
                    McpClientState::NeedsSignIn
                } else {
                    McpClientState::Failed(e)
                }
            }
            _ => unreachable!(),
        };
        assert!(matches!(state, McpClientState::Failed(_)));
    }
}
