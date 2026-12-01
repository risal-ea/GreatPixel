//! End to end: a real MCP client talks to the server over HTTP while a thread plays the editor's UI loop.

use gp_core::{Document, Owner, Rgba};
use gp_live::{Engine, Speed};
use gp_mcp::McpServer;
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation},
    transport::{StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig},
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

fn client(url: String, token: &str) -> StreamableHttpClientTransport<reqwest::Client> {
    StreamableHttpClientTransport::from_config(StreamableHttpClientTransportConfig::with_uri(url).auth_header(token.to_owned()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn agent_draws_over_http_and_bad_tokens_are_refused() {
    let (hub, mut engine) = Engine::new(|| {});
    let server = McpServer::start(hub, 0, "secret".into()).unwrap();

    // Stand-in for the editor's UI thread.
    let stop = Arc::new(AtomicBool::new(false));
    let ui = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            let mut doc = Document::new(8, 8);
            engine.speed = Speed::Instant;
            let start = std::time::Instant::now();
            while !stop.load(Ordering::Relaxed) {
                engine.update(&mut doc, start.elapsed().as_secs_f64());
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            (doc, engine.sessions.clone())
        })
    };

    let me = ClientConfig::new(ClientCapabilities::default(), Implementation::new("test-agent", "1"));
    let agent = me.clone().serve(client(server.info.url(), "secret")).await.expect("connects");
    let tools = agent.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "draw_grid"));
    let args = json!({"layer": "Layer 1", "frame": 1, "rows": ["0"]}).as_object().unwrap().clone();
    let result = agent.call_tool(CallToolRequestParams::new("draw_grid").with_arguments(args)).await.unwrap();
    assert_ne!(result.is_error, Some(true), "{result:?}");
    let bad = agent.call_tool(CallToolRequestParams::new("draw_grid").with_arguments(json!({"layer": "Nope", "frame": 1, "rows": ["0"]}).as_object().unwrap().clone())).await.unwrap();
    assert_eq!(bad.is_error, Some(true), "tool errors come back as readable results");

    assert!(me.serve(client(server.info.url(), "wrong")).await.is_err(), "wrong token refused");

    agent.cancel().await.ok();
    stop.store(true, Ordering::Relaxed);
    let (doc, sessions) = ui.join().unwrap();
    let l = doc.structure().layers[0].id;
    assert_eq!(doc.sprite.cel_buffer(l, doc.frame_id(0).unwrap()).unwrap().get(0, 0), Some(Rgba::BLACK));
    assert!(matches!(doc.history.entries()[0].owner, Owner::Agent(_)));
    assert_eq!(sessions[0].name, "test-agent", "session named after the MCP client");
}
