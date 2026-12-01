//! Application layer for the built-in chat: conversation state, the background agent job, and
//! provider construction from settings (keys come from the OS keychain).

use gp_ai::{
    AgentEvent, Finish, Message, Provider, StreamEvent, Usage, anthropic,
    openai::OpenAiCompat,
    pricing, secrets,
};
use gp_live::{Hub, SessionId};
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    Claude,
    OpenAiCompatible,
}

impl ProviderKind {
    /// Keychain account name for this provider's API key.
    pub fn key_id(self) -> &'static str {
        match self {
            ProviderKind::Claude => anthropic::PROVIDER,
            ProviderKind::OpenAiCompatible => "openai-compatible",
        }
    }
}

/// Persisted (non-secret) AI settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub provider: ProviderKind,
    pub claude_model: String,
    pub effort: String,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_vision: bool,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            provider: ProviderKind::Claude,
            claude_model: anthropic::DEFAULT_MODEL.into(),
            effort: "medium".into(),
            openai_base_url: "http://localhost:11434/v1".into(),
            openai_model: "llama3.2-vision".into(),
            openai_vision: true,
        }
    }
}

impl AiSettings {
    pub fn model_label(&self) -> String {
        match self.provider {
            ProviderKind::Claude => anthropic::MODELS.iter().find(|(id, _)| *id == self.claude_model).map_or(self.claude_model.clone(), |(_, l)| (*l).into()),
            ProviderKind::OpenAiCompatible => self.openai_model.clone(),
        }
    }

    fn build(&self) -> Result<Box<dyn Provider>, String> {
        Ok(match self.provider {
            ProviderKind::Claude => {
                let key = secrets::get(anthropic::PROVIDER).ok_or(NEED_KEY)?;
                Box::new(anthropic::Anthropic::new(key, self.claude_model.clone(), self.effort.clone()))
            }
            ProviderKind::OpenAiCompatible => Box::new(OpenAiCompat::new(
                self.openai_base_url.clone(),
                secrets::get(ProviderKind::OpenAiCompatible.key_id()),
                self.openai_model.clone(),
                self.openai_vision,
            )),
        })
    }
}

/// Shown wherever the chat can't run yet.
pub const NEED_KEY: &str = "Add an API key in Settings > AI provider to start chatting.";

const CHAT_PROMPT: &str = "\n\nYou are the assistant built into GreatPixel. Keep replies short: the user watches your edits appear \
on the canvas. Each user message starts with an [Editor] line describing what they are looking at.";

/// One entry in the visible transcript.
#[derive(Clone, Debug)]
pub enum Item {
    User(String),
    Assistant(String),
    Thinking(String),
    Tool { id: String, name: String, input: String, result: Option<(bool, String)> },
    Notice(String),
    Error(String),
}

/// Work to do on the document when a job finishes successfully (e.g. tidy AI in-between frames).
#[derive(Clone, Debug)]
pub struct AfterJob {
    pub frames: std::ops::RangeInclusive<usize>,
    pub layers: Vec<gp_core::LayerId>,
}

struct Job {
    cancel: CancellationToken,
    events: mpsc::UnboundedReceiver<AgentEvent>,
    done: oneshot::Receiver<(Finish, Vec<Message>)>,
    after: Option<AfterJob>,
}

pub struct Chat {
    rt: tokio::runtime::Runtime,
    pub items: Vec<Item>,
    history: Vec<Message>,
    job: Option<Job>,
    session: Option<(SessionId, String)>,
    pub usage: Usage,
    usage_model: String,
    pub input: String,
    pub include_selection: bool,
    /// Cached so the keychain isn't queried every frame.
    pub key_present: [bool; 2],
}

impl Chat {
    pub fn new() -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");
        let mut c = Self {
            rt,
            items: Vec::new(),
            history: Vec::new(),
            job: None,
            session: None,
            usage: Usage::default(),
            usage_model: String::new(),
            input: String::new(),
            include_selection: true,
            key_present: [false; 2],
        };
        c.refresh_keys();
        c
    }

    pub fn refresh_keys(&mut self) {
        self.key_present = [ProviderKind::Claude, ProviderKind::OpenAiCompatible].map(|p| secrets::get(p.key_id()).is_some());
    }

    pub fn has_key(&self, p: ProviderKind) -> bool {
        // Local OpenAI-compatible servers usually need no key.
        p == ProviderKind::OpenAiCompatible || self.key_present[p as usize]
    }

    pub fn is_running(&self) -> bool {
        self.job.is_some()
    }

    pub fn session(&self) -> Option<SessionId> {
        self.session.as_ref().map(|(id, _)| *id)
    }

    /// Forget the session (e.g. the user stopped it) so the next message opens a fresh one.
    pub fn drop_session(&mut self) {
        self.session = None;
    }

    pub fn clear(&mut self) {
        self.stop();
        self.items.clear();
        self.history.clear();
        self.usage = Usage::default();
    }

    pub fn stop(&mut self) {
        if let Some(j) = &self.job {
            j.cancel.cancel();
        }
    }

    /// Readable cost/usage summary.
    pub fn usage_text(&self) -> String {
        let u = &self.usage;
        let tokens = format!("{:.1}k in · {:.1}k out", (u.input + u.cache_read + u.cache_write) as f64 / 1000.0, u.output as f64 / 1000.0);
        match pricing::cost(&self.usage_model, u) {
            Some(c) => format!("~${c:.3} · {tokens}"),
            None => tokens,
        }
    }

    /// Starts a job for `text`. `context` is the [Editor] line describing the current view.
    pub fn send(&mut self, hub: &Hub, settings: &AiSettings, text: String, context: String, after: Option<AfterJob>) -> Result<(), String> {
        if self.is_running() {
            return Err("Wait for the current reply, or press Stop.".into());
        }
        let provider = settings.build()?;
        let label = format!("Chat · {}", provider.label());
        let session = match &self.session {
            Some((id, l)) if *l == label => *id,
            _ => {
                let id = hub.open_session(&label);
                self.session = Some((id, label));
                id
            }
        };
        self.usage_model = provider.model().to_owned();
        self.items.push(Item::User(text.clone()));
        let mut history = std::mem::take(&mut self.history);
        history.push(Message::user_text(format!("{context}\n{text}")));
        let (tx, events) = mpsc::unbounded_channel();
        let (done_tx, done) = oneshot::channel();
        let cancel = CancellationToken::new();
        let (hub, c) = (hub.clone(), cancel.clone());
        self.rt.spawn(async move {
            let system = format!("{}{CHAT_PROMPT}", gp_tools::AGENT_GUIDE);
            let finish = gp_ai::run_agent(provider.as_ref(), &system, &hub, session, &mut history, &c, &tx).await;
            let _ = done_tx.send((finish, history));
        });
        self.job = Some(Job { cancel, events, done, after });
        Ok(())
    }

    /// Drains streamed events into the transcript. Returns the follow-up work when a job succeeds.
    pub fn poll(&mut self) -> Option<AfterJob> {
        let job = self.job.as_mut()?;
        while let Ok(ev) = job.events.try_recv() {
            apply_event(&mut self.items, &mut self.usage, ev);
        }
        let (finish, history) = match job.done.try_recv() {
            Ok(r) => r,
            Err(oneshot::error::TryRecvError::Empty) => return None,
            Err(oneshot::error::TryRecvError::Closed) => (Finish::Error("the chat task ended unexpectedly".into()), Vec::new()),
        };
        let job = self.job.take().expect("job exists");
        self.history = history;
        let note = match &finish {
            Finish::Done => None,
            Finish::Stopped => Some(Item::Notice("Stopped.".into())),
            Finish::Refused(c) => Some(Item::Error(format!("The model declined this request{}.", c.as_ref().map(|c| format!(" ({c})")).unwrap_or_default()))),
            Finish::Truncated => Some(Item::Error("The reply was cut off mid tool call. Try a smaller request.".into())),
            Finish::IterationLimit => Some(Item::Notice(format!("Paused after {} steps. Say \"continue\" to keep going.", gp_ai::agent::MAX_ITERATIONS))),
            Finish::Error(e) => Some(Item::Error(e.clone())),
        };
        self.items.extend(note);
        (finish == Finish::Done).then_some(job.after).flatten()
    }
}

fn apply_event(items: &mut Vec<Item>, usage: &mut Usage, ev: AgentEvent) {
    match ev {
        AgentEvent::Stream(StreamEvent::Text(t)) => match items.last_mut() {
            Some(Item::Assistant(s)) => s.push_str(&t),
            _ => items.push(Item::Assistant(t)),
        },
        AgentEvent::Stream(StreamEvent::Thinking(t)) => match items.last_mut() {
            Some(Item::Thinking(s)) => s.push_str(&t),
            _ => items.push(Item::Thinking(t)),
        },
        AgentEvent::Stream(StreamEvent::ToolStart(_)) => {}
        AgentEvent::ToolCall { id, name, input } => items.push(Item::Tool { id, name, input: serde_json::to_string_pretty(&input).unwrap_or_default(), result: None }),
        AgentEvent::ToolResult { id, ok, text } => {
            if let Some(Item::Tool { result, .. }) = items.iter_mut().rev().find(|i| matches!(i, Item::Tool { id: tid, .. } if *tid == id)) {
                *result = Some((ok, text));
            }
        }
        AgentEvent::TurnDone(u) => *usage += u,
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_events_build_the_transcript() {
        let (mut items, mut usage) = (Vec::new(), Usage::default());
        for ev in [
            AgentEvent::Stream(StreamEvent::Thinking("hm".into())),
            AgentEvent::Stream(StreamEvent::Text("Hel".into())),
            AgentEvent::Stream(StreamEvent::Text("lo".into())),
            AgentEvent::ToolCall { id: "1".into(), name: "fill".into(), input: serde_json::json!({}) },
            AgentEvent::ToolResult { id: "1".into(), ok: true, text: "ok".into() },
            AgentEvent::TurnDone(Usage { input: 5, ..Default::default() }),
        ] {
            apply_event(&mut items, &mut usage, ev);
        }
        assert!(matches!(&items[1], Item::Assistant(s) if s == "Hello"));
        assert!(matches!(&items[2], Item::Tool { result: Some((true, _)), .. }));
        assert_eq!(usage.input, 5);
    }
}
