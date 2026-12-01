//! Provider-neutral conversation model.

use serde_json::Value;
use std::{future::Future, pin::Pin};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Text(String),
    /// PNG image (user attachments and tool results).
    Image(Vec<u8>),
    ToolUse { id: String, name: String, input: Value },
    ToolResult { id: String, content: Vec<Block>, is_error: bool },
    /// Provider-specific block (thinking, fallback markers…) replayed verbatim to the same provider
    /// and dropped for others.
    Opaque { provider: &'static str, raw: Value },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub blocks: Vec<Block>,
}

impl Message {
    pub fn user_text(t: impl Into<String>) -> Self {
        Self { role: Role::User, blocks: vec![Block::Text(t.into())] }
    }

    pub fn tool_uses(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
        self.blocks.iter().filter_map(|b| match b {
            Block::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }
}

/// Marker key an adapter puts in a tool input it could not parse (eager streaming can deliver
/// invalid JSON); the agent loop answers it with an `INVALID_JSON` error instead of running the tool.
pub const INVALID_JSON_KEY: &str = "__invalid_json";

pub fn parse_tool_input(raw: &str) -> Value {
    if raw.trim().is_empty() {
        return Value::Object(Default::default());
    }
    serde_json::from_str::<Value>(raw).ok().filter(Value::is_object).unwrap_or_else(|| serde_json::json!({ INVALID_JSON_KEY: raw }))
}

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

impl ToolDef {
    /// The shared registry from gp-tools.
    pub fn all() -> Vec<ToolDef> {
        gp_tools::specs().iter().map(|s| ToolDef { name: s.name.into(), description: s.description.into(), schema: s.schema.clone() }).collect()
    }
}

#[derive(Clone, Debug)]
pub struct TurnRequest {
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    /// Declined by a safety classifier (category if known).
    Refusal(Option<String>),
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, o: Usage) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }
}

#[derive(Clone, Debug)]
pub struct Turn {
    pub message: Message,
    pub stop: StopReason,
    pub usage: Usage,
}

/// Incremental output while a turn streams.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamEvent {
    Text(String),
    Thinking(String),
    ToolStart(String),
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("no API key set for {0} (Settings > AI provider)")]
    MissingKey(String),
    #[error("{status}: {message}")]
    Http { status: u16, message: String },
    #[error("network error: {0}")]
    Network(String),
    #[error("provider error: {0}")]
    Api(String),
    #[error("unexpected response: {0}")]
    Protocol(String),
}

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One chat-model backend. `on` receives streaming text/thinking as it arrives.
pub trait Provider: Send + Sync {
    /// Shown as the agent session name, e.g. "Claude (claude-opus-5-5)".
    fn label(&self) -> String;
    fn model(&self) -> &str;
    fn stream_turn<'a>(&'a self, req: &'a TurnRequest, on: &'a (dyn Fn(StreamEvent) + Send + Sync)) -> BoxFut<'a, Result<Turn, AiError>>;
}

/// Turns an HTTP error body into a readable message (`{"error": {"message": ...}}` in both APIs).
pub fn http_error(status: u16, body: &str) -> AiError {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(300).collect());
    let hint = match status {
        401 | 403 => " — check your API key",
        429 => " — rate limited, try again shortly",
        529 | 503 => " — the service is overloaded, try again shortly",
        _ => "",
    };
    AiError::Http { status, message: format!("{message}{hint}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_input_parsing_marks_invalid_json() {
        assert_eq!(parse_tool_input(""), serde_json::json!({}));
        assert_eq!(parse_tool_input("{\"a\":1}"), serde_json::json!({"a": 1}));
        assert_eq!(parse_tool_input("{\"a\":"), serde_json::json!({INVALID_JSON_KEY: "{\"a\":"}));
        assert_eq!(parse_tool_input("[1]")[INVALID_JSON_KEY], "[1]", "tool inputs must be objects");
    }

    #[test]
    fn http_errors_are_readable() {
        let e = http_error(401, r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#);
        assert_eq!(e.to_string(), "401: invalid x-api-key — check your API key");
    }
}
