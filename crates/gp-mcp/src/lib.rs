//! MCP server: exposes the shared tool registry (`gp-tools`) to any MCP client.
//!
//! - [`McpServer`] runs inside the editor: Streamable HTTP on 127.0.0.1 with a bearer token.
//! - [`run_stdio_bridge`] is for stdio-only clients (`greatpixel mcp`): it speaks MCP on
//!   stdin/stdout and forwards tool calls to the running editor.
//!
//! Each MCP connection becomes a live agent session in the editor (see `gp-live`).

mod bridge;
mod connection;
mod http;
mod server;

pub use bridge::{BridgeError, run_stdio_bridge};
pub use connection::ConnectionInfo;
pub use http::{DEFAULT_PORT, McpServer};
