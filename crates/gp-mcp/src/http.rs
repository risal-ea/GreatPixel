//! The in-editor MCP endpoint: Streamable HTTP on 127.0.0.1 only, guarded by a bearer token.

use crate::{connection::ConnectionInfo, server::GreatPixelServer};
use axum::{
    Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
};
use gp_live::Hub;
use rmcp::transport::{
    StreamableHttpServerConfig, StreamableHttpService, streamable_http_server::session::local::LocalSessionManager,
};
use std::{net::TcpListener, sync::Arc, thread::JoinHandle};
use tokio_util::sync::CancellationToken;

/// Preferred port; if taken, the OS picks a free one (the connection file records which).
pub const DEFAULT_PORT: u16 = 47_647;

pub struct McpServer {
    pub info: ConnectionInfo,
    cancel: CancellationToken,
    thread: Option<JoinHandle<()>>,
    published: bool,
}

impl McpServer {
    /// Binds synchronously (so errors surface immediately), then serves on a background runtime.
    pub fn start(hub: Hub, port: u16, token: String) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port)).or_else(|_| TcpListener::bind(("127.0.0.1", 0)))?;
        listener.set_nonblocking(true)?;
        let info = ConnectionInfo { port: listener.local_addr()?.port(), token };
        let cancel = CancellationToken::new();
        let (c, t) = (cancel.clone(), Arc::<str>::from(info.token.as_str()));
        let thread = std::thread::Builder::new().name("mcp-server".into()).spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");
            rt.block_on(serve(listener, hub, t, c));
        })?;
        Ok(Self { info, cancel, thread: Some(thread), published: false })
    }

    /// Writes the connection file so `greatpixel mcp` (the stdio bridge) can find this server.
    pub fn publish(&mut self) -> std::io::Result<()> {
        self.info.save()?;
        self.published = true;
        Ok(())
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if self.published {
            ConnectionInfo::remove();
        }
    }
}

async fn serve(listener: TcpListener, hub: Hub, token: Arc<str>, cancel: CancellationToken) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else { return };
    let mut config = StreamableHttpServerConfig::default();
    config.cancellation_token = cancel.child_token();
    let mcp = StreamableHttpService::new(move || Ok(GreatPixelServer::new(hub.clone())), Arc::new(LocalSessionManager::default()), config);
    let app = Router::new().nest_service("/mcp", mcp).layer(middleware::from_fn_with_state(token, require_token));
    let _ = axum::serve(listener, app).with_graceful_shutdown(cancel.cancelled_owned()).await;
}

async fn require_token(State(token): State<Arc<str>>, req: Request, next: Next) -> Response {
    let ok = req.headers().get("authorization").and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) == Some(&*token);
    if ok { next.run(req).await } else { (StatusCode::UNAUTHORIZED, "missing or wrong GreatPixel token").into_response() }
}
