//! The MCP server handler: lists the shared tools and forwards calls into a live session.

use gp_live::{Hub, Reply, SessionId};
use gp_tools::ToolKind;
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, InitializeRequestParams, InitializeResult,
        ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
};
use base64::Engine as _;
use std::sync::{Arc, Mutex, OnceLock};

/// Server metadata shared by the in-app server and the stdio bridge.
pub fn server_config() -> ServerConfig {
    ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
        .with_server_info(Implementation::new("greatpixel", env!("CARGO_PKG_VERSION")))
        .with_instructions(gp_tools::AGENT_GUIDE)
}

/// The shared tool registry in MCP form (built once).
pub fn tool_list() -> &'static [Tool] {
    static TOOLS: OnceLock<Vec<Tool>> = OnceLock::new();
    TOOLS.get_or_init(|| {
        gp_tools::specs()
            .iter()
            .map(|s| {
                let schema = s.schema.as_object().cloned().unwrap_or_default();
                let read = s.kind == ToolKind::Read;
                Tool::new(s.name, s.description, Arc::new(schema))
                    .with_title(s.title)
                    .with_annotations(ToolAnnotations::new().read_only(read).destructive(!read))
            })
            .collect()
    })
}

pub fn find_tool(name: &str) -> Option<Tool> {
    tool_list().iter().find(|t| t.name == name).cloned()
}

/// Converts an editor reply into MCP content (text, plus a PNG when the tool returned an image).
pub fn to_result(r: Result<Reply, String>) -> CallToolResult {
    match r {
        Ok(reply) => {
            let mut content = vec![ContentBlock::text(reply.text)];
            if let Some(png) = reply.image_png {
                content.push(ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(png), "image/png"));
            }
            CallToolResult::success(content)
        }
        // Tool errors go back as results so the model can read them and correct itself.
        Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
    }
}

/// One instance per MCP connection; the connection is one agent session in the editor.
pub struct GreatPixelServer {
    hub: Hub,
    session: Mutex<Option<SessionId>>,
}

impl GreatPixelServer {
    pub fn new(hub: Hub) -> Self {
        Self { hub, session: Mutex::new(None) }
    }

    fn session(&self, client_name: Option<&str>) -> SessionId {
        *self.session.lock().expect("not poisoned").get_or_insert_with(|| self.hub.open_session(client_name.unwrap_or("Agent")))
    }
}

impl Drop for GreatPixelServer {
    fn drop(&mut self) {
        if let Some(id) = *self.session.lock().expect("not poisoned") {
            self.hub.close_session(id);
        }
    }
}

impl ServerHandler for GreatPixelServer {
    fn get_info(&self) -> ServerConfig {
        server_config()
    }

    async fn initialize(&self, request: InitializeRequestParams, context: RequestContext<RoleServer>) -> Result<InitializeResult, McpError> {
        context.peer.set_peer_info(request.clone());
        self.session(Some(&request.client_info.name));
        self.negotiate_initialize(&request)
    }

    async fn list_tools(&self, _: Option<PaginatedRequestParams>, _: RequestContext<RoleServer>) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(tool_list().to_vec()))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        find_tool(name)
    }

    async fn call_tool(&self, request: CallToolRequestParams, context: RequestContext<RoleServer>) -> Result<CallToolResponse, McpError> {
        let name = context.peer.peer_info().map(|i| i.client_info.name.clone());
        let id = self.session(name.as_deref());
        let args = request.arguments.map(serde_json::Value::Object).unwrap_or_default();
        Ok(to_result(self.hub.call(id, &request.name, args).await).into())
    }
}
