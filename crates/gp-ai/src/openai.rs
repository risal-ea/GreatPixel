//! Any OpenAI-compatible Chat Completions server: OpenAI, OpenRouter, Ollama (`/v1`), LM Studio…

use crate::{
    model::{AiError, Block, BoxFut, Message, Provider, Role, StopReason, StreamEvent, Turn, TurnRequest, Usage, http_error, parse_tool_input},
    sse,
};
use base64::Engine as _;
use serde_json::{Value, json};

pub struct OpenAiCompat {
    client: reqwest::Client,
    base_url: String,
    key: Option<String>,
    model: String,
    /// Send images (tool results such as view_canvas) to the model.
    vision: bool,
}

impl OpenAiCompat {
    pub fn new(base_url: String, key: Option<String>, model: String, vision: bool) -> Self {
        Self { client: reqwest::Client::new(), base_url: base_url.trim_end_matches('/').to_owned(), key, model, vision }
    }

    pub fn body(&self, req: &TurnRequest) -> Value {
        let mut messages = vec![json!({"role": "system", "content": req.system})];
        for m in &req.messages {
            messages.extend(self.messages_json(m));
        }
        json!({
            "model": self.model,
            "stream": true,
            "stream_options": {"include_usage": true},
            "messages": messages,
            "tools": req.tools.iter().map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}})).collect::<Vec<_>>(),
        })
    }

    /// One neutral message can become several Chat Completions messages (tool results are separate
    /// `tool` messages, and their images must follow as a user message).
    fn messages_json(&self, m: &Message) -> Vec<Value> {
        let image = |png: &[u8]| json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))}});
        match m.role {
            Role::Assistant => {
                let text: String = m.blocks.iter().filter_map(|b| if let Block::Text(t) = b { Some(t.as_str()) } else { None }).collect();
                let calls: Vec<Value> = m
                    .tool_uses()
                    .map(|(id, name, input)| json!({"id": id, "type": "function", "function": {"name": name, "arguments": input.to_string()}}))
                    .collect();
                let mut msg = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { Value::String(text) }});
                if !calls.is_empty() {
                    msg["tool_calls"] = Value::Array(calls);
                }
                vec![msg]
            }
            Role::User => {
                let mut out = Vec::new();
                let mut parts = Vec::new();
                let mut late_images = Vec::new();
                for b in &m.blocks {
                    match b {
                        Block::Text(t) => parts.push(json!({"type": "text", "text": t})),
                        Block::Image(png) if self.vision => parts.push(image(png)),
                        Block::ToolResult { id, content, is_error } => {
                            let mut text: String = content.iter().filter_map(|c| if let Block::Text(t) = c { Some(t.as_str()) } else { None }).collect();
                            if *is_error {
                                text = format!("Error: {text}");
                            }
                            out.push(json!({"role": "tool", "tool_call_id": id, "content": text}));
                            if self.vision {
                                late_images.extend(content.iter().filter_map(|c| if let Block::Image(p) = c { Some(image(p)) } else { None }));
                            }
                        }
                        _ => {}
                    }
                }
                if !late_images.is_empty() {
                    parts.insert(0, json!({"type": "text", "text": "Images returned by the tools above:"}));
                    parts.extend(late_images);
                }
                if !parts.is_empty() {
                    out.push(json!({"role": "user", "content": parts}));
                }
                out
            }
        }
    }
}

impl Provider for OpenAiCompat {
    fn label(&self) -> String {
        self.model.clone()
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn stream_turn<'a>(&'a self, req: &'a TurnRequest, on: &'a (dyn Fn(StreamEvent) + Send + Sync)) -> BoxFut<'a, Result<Turn, AiError>> {
        Box::pin(async move {
            let mut http = self.client.post(format!("{}/chat/completions", self.base_url)).json(&self.body(req));
            if let Some(k) = self.key.as_deref().filter(|k| !k.is_empty()) {
                http = http.bearer_auth(k);
            }
            let resp = http.send().await.map_err(|e| AiError::Network(e.to_string()))?;
            let status = resp.status();
            if !status.is_success() {
                let text = resp.text().await.unwrap_or_default();
                return Err(http_error(status.as_u16(), &text));
            }
            let mut state = StreamState::default();
            sse::for_each_json(resp, |_, chunk| {
                state.on_chunk(&chunk, on);
                Ok(false)
            })
            .await?;
            Ok(state.finish())
        })
    }
}

/// Accumulates streamed chunks. Separate from HTTP for testing.
#[derive(Default)]
pub struct StreamState {
    text: String,
    /// (id, name, arguments JSON) by tool-call index.
    calls: Vec<(String, String, String)>,
    finish: Option<String>,
    usage: Usage,
}

impl StreamState {
    pub fn on_chunk(&mut self, chunk: &Value, on: &(dyn Fn(StreamEvent) + Send + Sync)) {
        if let Some(u) = chunk.get("usage").filter(|u| !u.is_null()) {
            self.usage.input = u["prompt_tokens"].as_u64().unwrap_or_default();
            self.usage.output = u["completion_tokens"].as_u64().unwrap_or_default();
        }
        let Some(choice) = chunk["choices"].get(0) else { return };
        let d = &choice["delta"];
        if let Some(t) = d["content"].as_str().filter(|t| !t.is_empty()) {
            self.text.push_str(t);
            on(StreamEvent::Text(t.to_owned()));
        }
        for tc in d["tool_calls"].as_array().into_iter().flatten() {
            let i = tc["index"].as_u64().unwrap_or(self.calls.len() as u64) as usize;
            if self.calls.len() <= i {
                self.calls.resize(i + 1, Default::default());
            }
            let call = &mut self.calls[i];
            if let Some(id) = tc["id"].as_str() {
                call.0 = id.to_owned();
            }
            if let Some(name) = tc["function"]["name"].as_str() {
                call.1.push_str(name);
                on(StreamEvent::ToolStart(name.to_owned()));
            }
            call.2.push_str(tc["function"]["arguments"].as_str().unwrap_or_default());
        }
        if let Some(f) = choice["finish_reason"].as_str() {
            self.finish = Some(f.to_owned());
        }
    }

    pub fn finish(self) -> Turn {
        let mut blocks = Vec::new();
        if !self.text.is_empty() {
            blocks.push(Block::Text(self.text));
        }
        let has_calls = !self.calls.is_empty();
        for (i, (id, name, args)) in self.calls.into_iter().enumerate() {
            let id = if id.is_empty() { format!("call_{i}") } else { id };
            blocks.push(Block::ToolUse { id, name, input: parse_tool_input(&args) });
        }
        // Some servers report "stop" even when they called tools.
        let stop = match self.finish.as_deref() {
            Some("length") => StopReason::MaxTokens,
            Some("content_filter") => StopReason::Refusal(None),
            _ if has_calls => StopReason::ToolUse,
            Some("stop") | None => StopReason::EndTurn,
            Some(other) => StopReason::Other(other.to_owned()),
        };
        Turn { message: Message { role: Role::Assistant, blocks }, stop, usage: self.usage }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_tool_calls_and_text_assemble() {
        let mut s = StreamState::default();
        let on = |_: StreamEvent| {};
        for c in [
            json!({"choices": [{"delta": {"content": "Sure. "}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1", "function": {"name": "fill", "arguments": "{\"x\":"}}]}}]}),
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": "1}"}}]}}]}),
            json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}),
            json!({"choices": [], "usage": {"prompt_tokens": 10, "completion_tokens": 3}}),
        ] {
            s.on_chunk(&c, &on);
        }
        let t = s.finish();
        assert_eq!(t.stop, StopReason::ToolUse, "tool calls win over a 'stop' finish reason");
        assert_eq!(t.message.blocks[0], Block::Text("Sure. ".into()));
        assert_eq!(t.message.tool_uses().next().unwrap(), ("c1", "fill", &json!({"x": 1})));
        assert_eq!(t.usage.input, 10);
    }

    #[test]
    fn tool_result_images_follow_as_a_user_message_only_with_vision() {
        let result = Message { role: Role::User, blocks: vec![Block::ToolResult { id: "c1".into(), content: vec![Block::Text("ok".into()), Block::Image(vec![9])], is_error: false }] };
        let with = OpenAiCompat::new("http://x/v1/".into(), None, "m".into(), true).messages_json(&result);
        assert_eq!(with.len(), 2);
        assert_eq!(with[0]["role"], "tool");
        assert_eq!(with[1]["content"][1]["type"], "image_url");
        let without = OpenAiCompat::new("http://x/v1".into(), None, "m".into(), false).messages_json(&result);
        assert_eq!(without.len(), 1);
    }
}
