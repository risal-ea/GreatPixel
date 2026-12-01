//! stdio ⇄ editor bridge for MCP clients that only launch commands
//! (e.g. `claude mcp add greatpixel -- greatpixel mcp`). Tools are listed locally (same binary,
//! same registry); calls are forwarded to the running editor over its HTTP endpoint.

use crate::{
    connection::ConnectionInfo,
    server::{find_tool, server_config, tool_list},
};
use rmcp::{
    ErrorData as McpError, RoleClient, RoleServer, ServerHandler, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, ClientCapabilities, ClientConfig, InitializeRequestParams, InitializeResult, ListToolsResult,
        PaginatedRequestParams, ServerConfig, Tool,
    },
    service::{RequestContext, RunningService},
    transport::{StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig},
};
use std::time::Duration;
use tokio::sync::OnceCell;

#[derive(Debug, thiserror::Error)]
pub enum BridgeError {
    #[error("GreatPixel is not running with agent connections enabled (Settings → Connect an agent)")]
    NotRunning,
    #[error("MCP error: {0}")]
    Mcp(String),
}

type Remote = RunningService<RoleClient, ClientConfig>;

struct Proxy {
    info: ConnectionInfo,
    remote: OnceCell<Remote>,
}

impl Proxy {
    /// Connects to the editor on first use, identifying as the real client so the editor shows its name.
    async fn remote(&self, client: Option<rmcp::model::Implementation>) -> Result<&Remote, McpError> {
        self.remote
            .get_or_try_init(|| async {
                let config = StreamableHttpClientTransportConfig::with_uri(self.info.url()).auth_header(self.info.token.clone());
                let transport = StreamableHttpClientTransport::from_config(config);
                let me = client.unwrap_or_else(|| rmcp::model::Implementation::new("agent", "0"));
                ClientConfig::new(ClientCapabilities::default(), me).serve(transport).await.map_err(|e| McpError::internal_error(e.to_string(), None))
            })
            .await
    }
}

impl ServerHandler for Proxy {
    fn get_info(&self) -> ServerConfig {
        server_config()
    }

    async fn initialize(&self, request: InitializeRequestParams, context: RequestContext<RoleServer>) -> Result<InitializeResult, McpError> {
        context.peer.set_peer_info(request.clone());
        self.remote(Some(request.client_info.clone())).await?;
        self.negotiate_initialize(&request)
    }

    async fn list_tools(&self, _: Option<PaginatedRequestParams>, _: RequestContext<RoleServer>) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tool_list().to_vec()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        find_tool(name)
    }

    async fn call_tool(&self, request: CallToolRequestParams, _: RequestContext<RoleServer>) -> Result<CallToolResponse, McpError> {
        let remote = self.remote(None).await?;
        Ok(remote.call_tool(request).await.map_err(|e| McpError::internal_error(e.to_string(), None))?.into())
    }
}

/// Runs until stdin closes. `launch_editor` starts the app if it isn't running yet.
pub async fn run_stdio_bridge(launch_editor: impl FnOnce()) -> Result<(), BridgeError> {
    let info = match reachable().await {
        Some(i) => i,
        None => {
            launch_editor();
            wait_for_editor().await.ok_or(BridgeError::NotRunning)?
        }
    };
    let service = Proxy { info, remote: OnceCell::new() }.serve(rmcp::transport::stdio()).await.map_err(|e| BridgeError::Mcp(e.to_string()))?;
    service.waiting().await.map_err(|e| BridgeError::Mcp(e.to_string()))?;
    Ok(())
}

async fn reachable() -> Option<ConnectionInfo> {
    let info = ConnectionInfo::load()?;
    tokio::net::TcpStream::connect(("127.0.0.1", info.port)).await.ok().map(|_| info)
}

async fn wait_for_editor() -> Option<ConnectionInfo> {
    for _ in 0..60 {
        if let Some(i) = reachable().await {
            return Some(i);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    None
}
