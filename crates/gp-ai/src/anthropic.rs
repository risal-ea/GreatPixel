//! Claude via the Anthropic Messages API (raw HTTP + SSE; Anthropic has no official Rust SDK).

use crate::{
    model::{AiError, Block, BoxFut, Message, Provider, Role, StopReason, StreamEvent, Turn, TurnRequest, Usage, http_error, parse_tool_input},
    sse,
};
use base64::Engine as _;
use serde_json::{Value, json};

pub const PROVIDER: &str = "anthropic";
const URL: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const MAX_TOKENS: u32 = 64_000;

/// Models offered in settings (id, label). Claude Opus 5.5 is the default.
pub const MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-5-5", "Claude Haiku 5.5"),
    ("claude-fable-5-2", "Claude Fable 5.2"),
];
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub struct Anthropic {
    client: reqwest::Client,
    key: String,
    model: String,
    effort: String,
}

impl Anthropic {
    pub fn new(key: String, model: String, effort: String) -> Self {
        Self { client: reqwest::Client::new(), key, model, effort }
    }

    /// The request body. Public for tests.
    pub fn body(&self, req: &TurnRequest) -> Value {
        let mut tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema, "eager_input_streaming": true}))
            .collect();
        // Cache breakpoint after the (stable) tool list.
        if let Some(last) = tools.last_mut() {
            last["cache_control"] = json!({"type": "ephemeral"});
        }
        let mut body = json!({
            "model": self.model,
            "max_tokens": MAX_TOKENS,
            "stream": true,
            "system": [{"type": "text", "text": req.system, "cache_control": {"type": "ephemeral"}}],
            "tools": tools,
            "messages": req.messages.iter().map(message_json).collect::<Vec<_>>(),
            "thinking": {"type": "adaptive", "display": "summarized"},
            "output_config": {"effort": self.effort},
            // Top-level automatic caching also caches the growing conversation.
            "cache_control": {"type": "ephemeral"},
        });
        if supports_fallback(&self.model) {
            body["fallbacks"] = json!("default");
        }
        body
    }
}

/// Server-side refusal fallback exists for these models; Haiku has none.
fn supports_fallback(model: &str) -> bool {
    !model.contains("haiku")
}

fn message_json(m: &Message) -> Value {
    let role = match m.role {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    json!({"role": role, "content": m.blocks.iter().filter_map(block_json).collect::<Vec<_>>()})
}

fn block_json(b: &Block) -> Option<Value> {
    Some(match b {
        Block::Text(t) => json!({"type": "text", "text": t}),
        Block::Image(png) => json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": base64::engine::general_purpose::STANDARD.encode(png)}}),
        Block::ToolUse { id, name, input } => json!({"type": "tool_use", "id": id, "name": name, "input": input}),
        Block::ToolResult { id, content, is_error } => {
            json!({"type": "tool_result", "tool_use_id": id, "is_error": is_error, "content": content.iter().filter_map(block_json).collect::<Vec<_>>()})
        }
        Block::Opaque { provider: PROVIDER, raw } => raw.clone(),
        Block::Opaque { .. } => return None,
    })
}

impl Provider for Anthropic {
    fn label(&self) -> String {
        MODELS.iter().find(|(id, _)| *id == self.model).map_or_else(|| self.model.clone(), |(_, l)| (*l).to_owned())
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn stream_turn<'a>(&'a self, req: &'a TurnRequest, on: &'a (dyn Fn(StreamEvent) + Send + Sync)) -> BoxFut<'a, Result<Turn, AiError>> {
        Box::pin(async move {
            let mut http = self
                .client
                .post(URL)
                .header("x-api-key", &self.key)
                .header("anthropic-version", API_VERSION)
                .header("content-type", "application/json");
            if supports_fallback(&self.model) {
                http = http.header("anthropic-beta", FALLBACK_BETA);
            }
            let resp = http.json(&self.body(req)).send().await.map_err(|e| AiError::Network(e.to_string()))?;
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                return Err(http_error(status.as_u16(), &text));
            }
            let mut state = StreamState::default();
            sse::for_each_json(resp, |_, ev| state.on_event(&ev, on)).await?;
            state.finish()
        })
    }
}

/// Accumulates one streamed response. Separate from HTTP so it can be tested with recorded events.
#[derive(Default)]
pub struct StreamState {
    /// Raw content blocks as they build up, plus pending tool-input JSON per block.
    blocks: Vec<(Value, String)>,
    stop: Option<StopReason>,
    usage: Usage,
    done: bool,
}

impl StreamState {
    /// Handles one event; returns true after `message_stop`.
    pub fn on_event(&mut self, ev: &Value, on: &(dyn Fn(StreamEvent) + Send + Sync)) -> Result<bool, AiError> {
        match ev["type"].as_str().unwrap_or_default() {
            "message_start" => self.add_usage(&ev["message"]["usage"]),
            "content_block_start" => {
                let block = ev["content_block"].clone();
                if block["type"] == "tool_use" {
                    on(StreamEvent::ToolStart(block["name"].as_str().unwrap_or_default().to_owned()));
                }
                let i = ev["index"].as_u64().unwrap_or(self.blocks.len() as u64) as usize;
                if self.blocks.len() <= i {
                    self.blocks.resize(i + 1, (Value::Null, String::new()));
                }
                self.blocks[i] = (block, String::new());
            }
            "content_block_delta" => {
                let i = ev["index"].as_u64().unwrap_or_default() as usize;
                let Some((block, json)) = self.blocks.get_mut(i) else { return Ok(false) };
                let d = &ev["delta"];
                match d["type"].as_str().unwrap_or_default() {
                    "text_delta" => append(block, "text", d["text"].as_str(), |t| on(StreamEvent::Text(t))),
                    "thinking_delta" => append(block, "thinking", d["thinking"].as_str(), |t| on(StreamEvent::Thinking(t))),
                    "signature_delta" => append(block, "signature", d["signature"].as_str(), |_| {}),
                    "input_json_delta" => json.push_str(d["partial_json"].as_str().unwrap_or_default()),
                    _ => {}
                }
            }
            "message_delta" => {
                let d = &ev["delta"];
                self.stop = d["stop_reason"].as_str().map(|s| match s {
                    "end_turn" | "stop_sequence" => StopReason::EndTurn,
                    "tool_use" => StopReason::ToolUse,
                    "max_tokens" => StopReason::MaxTokens,
                    "refusal" => StopReason::Refusal(d["stop_details"]["category"].as_str().map(str::to_owned)),
                    other => StopReason::Other(other.to_owned()),
                });
                // Output tokens in message_delta are cumulative for this message.
                if let Some(out) = ev["usage"]["output_tokens"].as_u64() {
                    self.usage.output = out;
                }
            }
            "message_stop" => {
                self.done = true;
                return Ok(true);
            }
            "error" => return Err(AiError::Api(ev["error"]["message"].as_str().unwrap_or("unknown error").to_owned())),
            _ => {} // ping and future event types
        }
        Ok(false)
    }

    fn add_usage(&mut self, u: &Value) {
        let n = |k: &str| u[k].as_u64().unwrap_or_default();
        self.usage.input += n("input_tokens");
        self.usage.cache_read += n("cache_read_input_tokens");
        self.usage.cache_write += n("cache_creation_input_tokens");
        self.usage.output += n("output_tokens");
    }

    pub fn finish(self) -> Result<Turn, AiError> {
        if !self.done && self.stop.is_none() {
            return Err(AiError::Network("the response stream ended early".into()));
        }
        let mut blocks: Vec<Block> = self
            .blocks
            .into_iter()
            .filter(|(b, _)| !b.is_null())
            .map(|(raw, json)| match raw["type"].as_str() {
                Some("text") => Block::Text(raw["text"].as_str().unwrap_or_default().to_owned()),
                Some("tool_use") => Block::ToolUse {
                    id: raw["id"].as_str().unwrap_or_default().to_owned(),
                    name: raw["name"].as_str().unwrap_or_default().to_owned(),
                    input: parse_tool_input(&json),
                },
                _ => Block::Opaque { provider: PROVIDER, raw },
            })
            .collect();
        drop_before_fallback(&mut blocks);
        Ok(Turn { message: Message { role: Role::Assistant, blocks }, stop: self.stop.unwrap_or(StopReason::EndTurn), usage: self.usage })
    }
}

fn append(block: &mut Value, key: &str, piece: Option<&str>, emit: impl FnOnce(String)) {
    let Some(piece) = piece else { return };
    let cur = block[key].as_str().unwrap_or_default().to_owned();
    block[key] = Value::String(cur + piece);
    emit(piece.to_owned());
}

/// After a mid-output refusal fallback, everything before the last `fallback` block except text and
/// the fallback markers themselves is dropped: it must not be echoed back, and its tool calls never ran.
fn drop_before_fallback(blocks: &mut Vec<Block>) {
    let is_fallback = |b: &Block| matches!(b, Block::Opaque { raw, .. } if raw["type"] == "fallback");
    let Some(last) = blocks.iter().rposition(is_fallback) else { return };
    let mut i = 0;
    blocks.retain(|b| {
        let keep = i >= last || matches!(b, Block::Text(_)) || is_fallback(b);
        i += 1;
        keep
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{INVALID_JSON_KEY, ToolDef};
    use std::sync::Mutex;

    fn run(events: &[Value]) -> (Result<Turn, AiError>, Vec<StreamEvent>) {
        let seen = Mutex::new(Vec::new());
        let on = |e: StreamEvent| seen.lock().unwrap().push(e);
        let mut s = StreamState::default();
        for e in events {
            if let Err(err) = s.on_event(e, &on) {
                return (Err(err), seen.into_inner().unwrap());
            }
        }
        (s.finish(), seen.into_inner().unwrap())
    }

    #[test]
    fn text_thinking_and_tool_use_stream_into_one_turn() {
        let (turn, seen) = run(&[
            json!({"type": "message_start", "message": {"usage": {"input_tokens": 100, "cache_read_input_tokens": 50, "output_tokens": 1}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "Plan"}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Drawing "}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "now."}}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t1", "name": "draw_grid", "input": {}}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"frame\":"}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "1}"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 42}}),
            json!({"type": "message_stop"}),
        ]);
        let turn = turn.unwrap();
        assert_eq!(turn.stop, StopReason::ToolUse);
        assert_eq!(turn.usage, Usage { input: 100, output: 42, cache_read: 50, cache_write: 0 });
        assert!(matches!(&turn.message.blocks[0], Block::Opaque { raw, .. } if raw["thinking"] == "Plan" && raw["signature"] == "sig"));
        assert_eq!(turn.message.blocks[1], Block::Text("Drawing now.".into()));
        assert_eq!(turn.message.tool_uses().next().unwrap().2, &json!({"frame": 1}));
        assert!(seen.contains(&StreamEvent::ToolStart("draw_grid".into())));
    }

    #[test]
    fn invalid_tool_json_is_marked_not_dropped() {
        let (turn, _) = run(&[
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t", "name": "fill", "input": {}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"x\": 1,"}}),
            json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}, "usage": {"output_tokens": 5}}),
            json!({"type": "message_stop"}),
        ]);
        let turn = turn.unwrap();
        assert_eq!(turn.stop, StopReason::MaxTokens);
        assert!(turn.message.tool_uses().next().unwrap().2.get(INVALID_JSON_KEY).is_some());
    }

    #[test]
    fn refusal_category_and_error_events() {
        let (turn, _) = run(&[json!({"type": "message_delta", "delta": {"stop_reason": "refusal", "stop_details": {"category": "cyber"}}}), json!({"type": "message_stop"})]);
        assert_eq!(turn.unwrap().stop, StopReason::Refusal(Some("cyber".into())));
        let (err, _) = run(&[json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})]);
        assert!(err.unwrap_err().to_string().contains("Overloaded"));
    }

    #[test]
    fn blocks_before_a_mid_stream_fallback_are_not_echoed() {
        let mut blocks = vec![
            Block::Opaque { provider: PROVIDER, raw: json!({"type": "thinking"}) },
            Block::Text("partial".into()),
            Block::ToolUse { id: "x".into(), name: "fill".into(), input: json!({}) },
            Block::Opaque { provider: PROVIDER, raw: json!({"type": "fallback"}) },
            Block::Opaque { provider: PROVIDER, raw: json!({"type": "thinking"}) },
            Block::Text("rest".into()),
        ];
        drop_before_fallback(&mut blocks);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0], Block::Text("partial".into()));
        assert!(matches!(&blocks[1], Block::Opaque { raw, .. } if raw["type"] == "fallback"));
    }

    #[test]
    fn request_body_caches_tools_and_system_and_sets_current_api_fields() {
        let p = Anthropic::new("k".into(), DEFAULT_MODEL.into(), "medium".into());
        let req = TurnRequest {
            system: "sys".into(),
            messages: vec![
                Message::user_text("hi"),
                Message { role: Role::User, blocks: vec![Block::ToolResult { id: "t".into(), content: vec![Block::Text("ok".into()), Block::Image(vec![1, 2])], is_error: false }] },
                Message { role: Role::Assistant, blocks: vec![Block::Opaque { provider: "openai", raw: json!({}) }] },
            ],
            tools: vec![ToolDef { name: "a".into(), description: "d".into(), schema: json!({"type": "object"}) }],
        };
        let b = p.body(&req);
        assert_eq!(b["tools"][0]["eager_input_streaming"], true);
        assert_eq!(b["tools"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["thinking"]["type"], "adaptive");
        assert_eq!(b["output_config"]["effort"], "medium");
        assert_eq!(b["fallbacks"], "default");
        assert!(b.get("temperature").is_none());
        assert_eq!(b["messages"][1]["content"][0]["content"][1]["type"], "image");
        assert_eq!(b["messages"][2]["content"].as_array().unwrap().len(), 0, "other providers' opaque blocks are dropped");
        let haiku = Anthropic::new("k".into(), "claude-haiku-5-5".into(), "low".into());
        assert!(haiku.body(&req).get("fallbacks").is_none());
    }
}
