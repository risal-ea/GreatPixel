//! The provider-neutral agent loop: stream a turn, run its tool calls through the live session
//! (so the user sees them, and can pause/reject/undo), feed results back, repeat.

use crate::model::{Block, INVALID_JSON_KEY, Message, Provider, Role, StopReason, StreamEvent, ToolDef, TurnRequest, Usage};
use gp_live::{Hub, Reply, SessionId};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

/// Hard cap on model turns per user message.
pub const MAX_ITERATIONS: usize = 40;

/// What the chat UI shows while the agent works.
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    Stream(StreamEvent),
    ToolCall { id: String, name: String, input: Value },
    ToolResult { id: String, ok: bool, text: String },
    /// A model turn finished (assistant message appended to the history).
    TurnDone(Usage),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    Done,
    /// The user pressed Stop (in chat or on the agent's session).
    Stopped,
    Refused(Option<String>),
    /// The reply hit the output limit in the middle of a tool call.
    Truncated,
    IterationLimit,
    Error(String),
}

/// Runs until the model stops calling tools. `history` must end with the new user message and is
/// extended in place with every assistant turn and tool-result message.
pub async fn run_agent(
    provider: &dyn Provider,
    system: &str,
    hub: &Hub,
    session: SessionId,
    history: &mut Vec<Message>,
    cancel: &CancellationToken,
    events: &UnboundedSender<AgentEvent>,
) -> Finish {
    let tools = ToolDef::all();
    let emit = |e: AgentEvent| {
        let _ = events.send(e);
    };
    let on_stream = |e: StreamEvent| emit(AgentEvent::Stream(e));
    for _ in 0..MAX_ITERATIONS {
        let req = TurnRequest { system: system.to_owned(), messages: history.clone(), tools: tools.clone() };
        // `biased`: a pending cancel always wins over a ready result.
        let turn = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Finish::Stopped,
            t = provider.stream_turn(&req, &on_stream) => t,
        };
        let turn = match turn {
            Ok(t) => t,
            Err(e) => return Finish::Error(e.to_string()),
        };
        emit(AgentEvent::TurnDone(turn.usage));
        let calls: Vec<(String, String, Value)> = turn.message.tool_uses().map(|(i, n, v)| (i.to_owned(), n.to_owned(), v.clone())).collect();
        let stop = turn.stop.clone();
        history.push(turn.message);
        match stop {
            // A refusal or truncation can cut a tool call off mid-input: never run that turn's tools.
            StopReason::Refusal(category) => return Finish::Refused(category),
            StopReason::MaxTokens if !calls.is_empty() => return Finish::Truncated,
            _ if calls.is_empty() => return Finish::Done,
            _ => {}
        }

        let mut results = Vec::with_capacity(calls.len());
        let mut stopped = false;
        for (id, name, input) in calls {
            emit(AgentEvent::ToolCall { id: id.clone(), name: name.clone(), input: input.clone() });
            let reply = if let Some(raw) = input.get(INVALID_JSON_KEY) {
                Err(json!({ "INVALID_JSON": raw }).to_string())
            } else if stopped {
                Err("Skipped: the user stopped this session.".into())
            } else {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Finish::Stopped,
                    r = hub.call(session, &name, input) => r,
                }
            };
            stopped |= reply.as_ref().is_err_and(|e| e.starts_with("Stopped by the user"));
            emit(AgentEvent::ToolResult { id: id.clone(), ok: reply.is_ok(), text: reply.as_ref().map_or_else(Clone::clone, |r| r.text.clone()) });
            results.push(tool_result(id, reply));
        }
        // Every tool_use gets its result, all in one message.
        history.push(Message { role: Role::User, blocks: results });
        if stopped {
            return Finish::Stopped;
        }
    }
    Finish::IterationLimit
}

fn tool_result(id: String, reply: Result<Reply, String>) -> Block {
    match reply {
        Ok(r) => {
            let mut content = vec![Block::Text(r.text)];
            content.extend(r.image_png.map(Block::Image));
            Block::ToolResult { id, content, is_error: false }
        }
        Err(e) => Block::ToolResult { id, content: vec![Block::Text(e)], is_error: true },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AiError, BoxFut, Turn};
    use gp_core::Document;
    use gp_live::{Engine, Speed};
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    };

    /// Replays scripted turns and records what it was sent.
    struct Script {
        turns: Mutex<Vec<Turn>>,
        seen: Mutex<Vec<TurnRequest>>,
    }

    impl Script {
        fn new(turns: Vec<Turn>) -> Self {
            Self { turns: Mutex::new(turns.into_iter().rev().collect()), seen: Mutex::new(Vec::new()) }
        }
    }

    impl Provider for Script {
        fn label(&self) -> String {
            "script".into()
        }
        fn model(&self) -> &str {
            "script"
        }
        fn stream_turn<'a>(&'a self, req: &'a TurnRequest, on: &'a (dyn Fn(StreamEvent) + Send + Sync)) -> BoxFut<'a, Result<Turn, AiError>> {
            self.seen.lock().unwrap().push(req.clone());
            on(StreamEvent::Text("…".into()));
            let t = self.turns.lock().unwrap().pop();
            Box::pin(async move { t.ok_or_else(|| AiError::Api("script exhausted".into())) })
        }
    }

    fn turn(blocks: Vec<Block>, stop: StopReason) -> Turn {
        Turn { message: Message { role: Role::Assistant, blocks }, stop, usage: Usage::default() }
    }

    fn tool(id: &str, name: &str, input: Value) -> Block {
        Block::ToolUse { id: id.into(), name: name.into(), input }
    }

    /// Runs the agent with a real hub/engine; a thread plays the editor's UI loop.
    async fn run(script: &Script, cancel: CancellationToken) -> (Finish, Vec<Message>, Document) {
        let (hub, mut engine) = Engine::new(|| {});
        let stop = Arc::new(AtomicBool::new(false));
        let ui = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut doc = Document::new(8, 8);
                engine.speed = Speed::Instant;
                while !stop.load(Ordering::Relaxed) {
                    engine.update(&mut doc, 0.0);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                doc
            })
        };
        let session = hub.open_session("chat");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut history = vec![Message::user_text("draw")];
        let finish = run_agent(script, "sys", &hub, session, &mut history, &cancel, &tx).await;
        stop.store(true, Ordering::Relaxed);
        (finish, history, ui.join().unwrap())
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tools_run_and_results_feed_back() {
        let draw = json!({"layer": "Layer 1", "frame": 1, "rows": ["0"]});
        let script = Script::new(vec![
            turn(vec![Block::Text("ok".into()), tool("a", "draw_grid", draw), tool("b", "fill", json!({"bad": true}))], StopReason::ToolUse),
            turn(vec![Block::Text("done".into())], StopReason::EndTurn),
        ]);
        let (finish, history, doc) = run(&script, CancellationToken::new()).await;
        assert_eq!(finish, Finish::Done);
        let Block::ToolResult { is_error: a_err, .. } = &history[2].blocks[0] else { panic!() };
        let Block::ToolResult { is_error: b_err, .. } = &history[2].blocks[1] else { panic!() };
        assert!(!a_err && *b_err, "good call succeeds, bad args come back as an error result");
        assert_eq!(history.len(), 4);
        assert_eq!(script.seen.lock().unwrap()[1].messages.len(), 3, "second request carries the tool results");
        assert_eq!(doc.history.entries().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refusal_and_truncation_never_run_tools() {
        let call = tool("a", "draw_grid", json!({"layer": "Layer 1", "frame": 1, "rows": ["0"]}));
        let (finish, _, doc) = run(&Script::new(vec![turn(vec![call.clone()], StopReason::Refusal(Some("cyber".into())))]), CancellationToken::new()).await;
        assert_eq!(finish, Finish::Refused(Some("cyber".into())));
        assert!(doc.history.entries().is_empty());
        let (finish, _, doc) = run(&Script::new(vec![turn(vec![call], StopReason::MaxTokens)]), CancellationToken::new()).await;
        assert_eq!(finish, Finish::Truncated);
        assert!(doc.history.entries().is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn invalid_json_is_answered_not_executed() {
        let script = Script::new(vec![
            turn(vec![tool("a", "fill", json!({ INVALID_JSON_KEY: "{\"x\":" }))], StopReason::ToolUse),
            turn(vec![Block::Text("sorry".into())], StopReason::EndTurn),
        ]);
        let (finish, history, _) = run(&script, CancellationToken::new()).await;
        assert_eq!(finish, Finish::Done);
        let Block::ToolResult { content, is_error: true, .. } = &history[2].blocks[0] else { panic!() };
        assert!(matches!(&content[0], Block::Text(t) if t.contains("INVALID_JSON")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancel_stops_before_the_next_turn() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let (finish, _, _) = run(&Script::new(vec![turn(vec![Block::Text("x".into())], StopReason::EndTurn)]), cancel).await;
        assert_eq!(finish, Finish::Stopped);
    }
}
