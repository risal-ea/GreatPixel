//! Live agent sessions.
//!
//! Agents run on async threads and talk to a [`Hub`]. The UI thread owns the document and drives an
//! [`Engine`] once per frame: it runs queued tool calls one at a time, holds them while a session is
//! paused, waits for the user in approve mode, and replays each edit pixel by pixel ("stroke
//! playback") before answering the agent. Every edit is owned by `Owner::Agent(session id)`, so a
//! whole session can be undone.

use gp_core::{Document, Owner, PixelBuffer, RevertReport, composite};
use gp_tools::{ToolKind, ToolOutput};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
};
use tokio::sync::oneshot;

pub type SessionId = u32;

/// Colorblind-friendly agent colors, assigned round-robin.
pub const AGENT_COLORS: [[u8; 3]; 6] = [[86, 180, 233], [230, 159, 0], [0, 158, 115], [204, 121, 167], [240, 228, 66], [213, 94, 0]];

/// What an agent gets back from a tool call.
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub text: String,
    pub image_png: Option<Vec<u8>>,
}

type ReplyTx = oneshot::Sender<Result<Reply, String>>;

struct CallRequest {
    session: SessionId,
    tool: String,
    args: Value,
    reply: ReplyTx,
}

enum Msg {
    Open { id: SessionId, name: String },
    Call(CallRequest),
    Close(SessionId),
}

/// Thread-safe handle agents use. Cheap to clone.
#[derive(Clone)]
pub struct Hub {
    tx: mpsc::Sender<Msg>,
    wake: Arc<dyn Fn() + Send + Sync>,
    next_id: Arc<AtomicU32>,
}

impl Hub {
    pub fn open_session(&self, name: &str) -> SessionId {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(Msg::Open { id, name: name.to_owned() });
        id
    }

    pub fn close_session(&self, id: SessionId) {
        self.send(Msg::Close(id));
    }

    /// Queues a tool call and waits until the editor has run (and replayed) it.
    pub async fn call(&self, session: SessionId, tool: &str, args: Value) -> Result<Reply, String> {
        let (reply, rx) = oneshot::channel();
        self.send(Msg::Call(CallRequest { session, tool: tool.to_owned(), args, reply }));
        rx.await.unwrap_or_else(|_| Err("the editor closed".into()))
    }

    fn send(&self, m: Msg) {
        if self.tx.send(m).is_ok() {
            (self.wake)();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Running,
    Paused,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub id: SessionId,
    pub name: String,
    pub color: [u8; 3],
    pub state: SessionState,
    /// Every edit waits for the user's Accept/Reject.
    pub approve: bool,
    pub connected: bool,
    /// Last thing the agent did, for the Agents panel.
    pub activity: String,
    pub calls: u32,
}

impl Session {
    pub fn owner(&self) -> Owner {
        Owner::Agent(self.id)
    }
}

/// How fast edits are replayed on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Speed {
    #[default]
    Watch,
    Fast,
    Instant,
}

impl Speed {
    pub const ALL: [Speed; 3] = [Speed::Watch, Speed::Fast, Speed::Instant];

    pub fn name(self) -> &'static str {
        match self {
            Speed::Watch => "Watch",
            Speed::Fast => "4×",
            Speed::Instant => "Instant",
        }
    }

    /// Replay time for `n` pixels: a steady pace, but never too short to see or too long to wait.
    fn duration(self, n: usize) -> f64 {
        let (px_per_s, min, max) = match self {
            Speed::Watch => (90.0, 0.15, 2.0),
            Speed::Fast => (360.0, 0.05, 0.6),
            Speed::Instant => return 0.0,
        };
        (n as f64 / px_per_s).clamp(min, max)
    }
}

/// An edit being replayed: pixels after `shown` still display their `before` color.
pub struct Reveal {
    /// Unique per edit; views key texture caches on it.
    pub id: u64,
    pub session: SessionId,
    pub frame: usize,
    pub before: PixelBuffer,
    pub pixels: Vec<(i32, i32)>,
    pub shown: usize,
    start: f64,
    duration: f64,
}

/// An edit waiting for the user's decision, shown as a ghost.
pub struct Approval {
    /// Unique per pending edit; views key texture caches on it.
    pub id: u64,
    pub session: SessionId,
    pub tool: String,
    pub frame: usize,
    /// The frame as it would look after the edit.
    pub preview: PixelBuffer,
}

enum Active {
    Approving(CallRequest, Approval),
    Revealing(ReplyTx, Reply, Reveal),
}

/// What the UI should do after [`Engine::update`].
#[derive(Default, Debug, PartialEq)]
pub struct Update {
    /// Keep repainting (playback or a queued call in progress).
    pub busy: bool,
    /// Show this frame so the user sees the agent work.
    pub follow_frame: Option<usize>,
}

pub struct Engine {
    rx: mpsc::Receiver<Msg>,
    pub sessions: Vec<Session>,
    queue: VecDeque<CallRequest>,
    active: Option<Active>,
    pub speed: Speed,
    /// Jump to the frame an agent is editing.
    pub follow: bool,
    next_edit_id: u64,
}

impl Engine {
    /// Creates the hub/engine pair. `wake` is called from agent threads to request a repaint.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> (Hub, Engine) {
        let (tx, rx) = mpsc::channel();
        let hub = Hub { tx, wake: Arc::new(wake), next_id: Arc::new(AtomicU32::new(1)) };
        (hub, Engine { rx, sessions: Vec::new(), queue: VecDeque::new(), active: None, speed: Speed::default(), follow: true, next_edit_id: 0 })
    }

    pub fn session(&self, id: SessionId) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    fn session_mut(&mut self, id: SessionId) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.id == id)
    }

    /// Calls waiting to run.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    pub fn connected_count(&self) -> usize {
        self.sessions.iter().filter(|s| s.connected).count()
    }

    pub fn reveal(&self) -> Option<&Reveal> {
        match &self.active {
            Some(Active::Revealing(_, _, r)) => Some(r),
            _ => None,
        }
    }

    pub fn approval(&self) -> Option<&Approval> {
        match &self.active {
            Some(Active::Approving(_, a)) => Some(a),
            _ => None,
        }
    }

    /// Where the agent's cursor is (session, pixel) during playback.
    pub fn cursor(&self) -> Option<(SessionId, (i32, i32))> {
        self.reveal().and_then(|r| r.pixels.get(r.shown.saturating_sub(1)).map(|&p| (r.session, p)))
    }

    /// Advances everything; call once per UI frame with the current time in seconds.
    pub fn update(&mut self, doc: &mut Document, now: f64) -> Update {
        self.drain_messages();
        let mut up = Update::default();
        if let Some(Active::Revealing(_, _, r)) = &mut self.active {
            r.shown = if r.duration <= 0.0 { r.pixels.len() } else { ((now - r.start) / r.duration * r.pixels.len() as f64).ceil() as usize };
            r.shown = r.shown.min(r.pixels.len());
            up.follow_frame = Some(r.frame);
            if r.shown == r.pixels.len()
                && let Some(Active::Revealing(tx, reply, _)) = self.active.take()
            {
                let _ = tx.send(Ok(reply));
            }
        }
        // Run calls until one needs time on screen (playback or approval).
        while self.active.is_none() {
            let Some(req) = self.next_runnable() else { break };
            self.start(doc, req, now);
        }
        if let Some(a) = self.approval() {
            up.follow_frame = Some(a.frame);
        }
        if !self.follow {
            up.follow_frame = None;
        }
        up.busy = self.active.is_some() || !self.queue.is_empty();
        up
    }

    fn drain_messages(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Open { id, name } => {
                    let color = AGENT_COLORS[(id as usize - 1) % AGENT_COLORS.len()];
                    self.sessions.push(Session {
                        id,
                        name,
                        color,
                        state: SessionState::Running,
                        approve: false,
                        connected: true,
                        activity: "Connected".into(),
                        calls: 0,
                    });
                }
                Msg::Close(id) => {
                    if let Some(s) = self.session_mut(id) {
                        s.connected = false;
                        s.activity = "Disconnected".into();
                    }
                    self.fail_queued(id, "session closed");
                }
                Msg::Call(req) => match self.session(req.session).map(|s| s.state) {
                    Some(SessionState::Stopped) => {
                        let _ = req.reply.send(Err("Stopped by the user. Do not continue.".into()));
                    }
                    Some(_) => self.queue.push_back(req),
                    None => {
                        let _ = req.reply.send(Err("unknown session".into()));
                    }
                },
            }
        }
    }

    /// Oldest call whose session may run. Reads run even while paused (they change nothing).
    fn next_runnable(&mut self) -> Option<CallRequest> {
        let i = self.queue.iter().position(|r| {
            let read = gp_tools::spec(&r.tool).is_some_and(|s| s.kind == ToolKind::Read);
            self.session(r.session).is_some_and(|s| s.state == SessionState::Running || read)
        })?;
        self.queue.remove(i)
    }

    fn start(&mut self, doc: &mut Document, req: CallRequest, now: f64) {
        let Some(sess) = self.session(req.session).cloned() else { return };
        let is_edit = gp_tools::spec(&req.tool).is_some_and(|s| s.kind == ToolKind::Edit);
        if is_edit && sess.approve {
            // Dry-run on a copy so the user sees the result before it happens.
            let mut scratch = Document::from_sprite(doc.sprite.clone());
            match gp_tools::call(&mut scratch, sess.owner(), &req.tool, req.args.clone()) {
                Ok(out) => {
                    let frame = out.effect.as_ref().map_or(target_frame(&req.args, doc), |e| e.frame);
                    let approval = Approval { id: self.edit_id(), session: sess.id, tool: req.tool.clone(), frame, preview: frame_composite(&scratch, frame) };
                    self.note(req.session, format!("Waiting for approval: {}", req.tool));
                    self.active = Some(Active::Approving(req, approval));
                }
                Err(e) => {
                    let _ = req.reply.send(Err(e.to_string()));
                }
            }
            return;
        }
        self.execute(doc, req, now);
    }

    fn execute(&mut self, doc: &mut Document, req: CallRequest, now: f64) {
        let Some(owner) = self.session(req.session).map(Session::owner) else { return };
        // Capture the target frame's look first so playback can reveal the change gradually.
        let target = target_frame(&req.args, doc);
        let before = frame_composite(doc, target);
        let result = gp_tools::call(doc, owner, &req.tool, req.args);
        self.note(req.session, format!("{} · {}", req.tool, result.as_ref().map_or_else(|e| format!("error: {e}"), |o| short(&o.text))));
        match result {
            Ok(ToolOutput { text, image_png, effect: Some(e) }) if e.frame == target && !e.pixels.is_empty() => {
                let duration = self.speed.duration(e.pixels.len());
                let reveal = Reveal { id: self.edit_id(), session: req.session, frame: e.frame, before, pixels: e.pixels, shown: 0, start: now, duration };
                self.active = Some(Active::Revealing(req.reply, Reply { text, image_png }, reveal));
            }
            Ok(out) => {
                let _ = req.reply.send(Ok(Reply { text: out.text, image_png: out.image_png }));
            }
            Err(e) => {
                let _ = req.reply.send(Err(e.to_string()));
            }
        }
    }

    fn edit_id(&mut self) -> u64 {
        self.next_edit_id += 1;
        self.next_edit_id
    }

    fn note(&mut self, id: SessionId, activity: String) {
        if let Some(s) = self.session_mut(id) {
            s.activity = activity;
            s.calls += 1;
        }
    }

    fn fail_queued(&mut self, id: SessionId, why: &str) {
        let (fail, keep): (Vec<_>, Vec<_>) = self.queue.drain(..).partition(|r| r.session == id);
        self.queue = keep.into();
        for r in fail {
            let _ = r.reply.send(Err(why.into()));
        }
        if matches!(&self.active, Some(Active::Approving(r, _)) if r.session == id)
            && let Some(Active::Approving(r, _)) = self.active.take()
        {
            let _ = r.reply.send(Err(why.into()));
        }
    }

    // ---------- user controls ----------

    /// Runs the edit waiting for approval.
    pub fn accept(&mut self, doc: &mut Document, now: f64) {
        if let Some(Active::Approving(req, _)) = self.active.take() {
            self.execute(doc, req, now);
        }
    }

    pub fn reject(&mut self) {
        if let Some(Active::Approving(req, _)) = self.active.take() {
            self.note(req.session, "Edit rejected".into());
            let _ = req.reply.send(Err("The user rejected this edit. Ask what they want or try something different.".into()));
        }
    }

    pub fn set_state(&mut self, id: SessionId, state: SessionState) {
        if let Some(s) = self.session_mut(id) {
            s.state = state;
            s.activity = format!("{state:?}");
        }
        if state == SessionState::Stopped {
            self.fail_queued(id, "Stopped by the user. Do not continue.");
        }
    }

    pub fn set_all(&mut self, state: SessionState) {
        let ids: Vec<_> = self.sessions.iter().filter(|s| s.state != SessionState::Stopped).map(|s| s.id).collect();
        for id in ids {
            self.set_state(id, state);
        }
    }

    pub fn set_approve(&mut self, id: SessionId, on: bool) {
        if let Some(s) = self.session_mut(id) {
            s.approve = on;
        }
    }

    /// Undoes everything the session did (keeping later edits by others) as one undoable step.
    pub fn undo_session(&mut self, doc: &mut Document, id: SessionId) -> Option<RevertReport> {
        let s = self.session(id)?;
        Some(doc.revert_owner(s.owner(), Owner::User, &format!("Undo {}", s.name)))
    }

    /// Drops disconnected sessions from the list.
    pub fn forget_disconnected(&mut self) {
        self.sessions.retain(|s| s.connected);
    }
}

/// 0-based frame named by a tool's `frame` argument (1-based), else frame 0.
fn target_frame(args: &Value, doc: &Document) -> usize {
    let n = doc.structure().frames.len();
    args.get("frame").and_then(Value::as_u64).map_or(0, |f| (f as usize).saturating_sub(1)).min(n.saturating_sub(1))
}

fn frame_composite(doc: &Document, frame: usize) -> PixelBuffer {
    doc.frame_id(frame).map_or_else(|_| PixelBuffer::new(doc.sprite.width(), doc.sprite.height()), |f| composite::composite_frame(&doc.sprite, f))
}

fn short(s: &str) -> String {
    let line = s.lines().next().unwrap_or_default();
    if line.chars().count() > 60 { format!("{}…", line.chars().take(60).collect::<String>()) } else { line.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gp_core::Rgba;
    use serde_json::json;

    fn setup() -> (Hub, Engine, Document) {
        let (hub, engine) = Engine::new(|| {});
        (hub, engine, Document::new(8, 8))
    }

    fn draw(x: i32) -> Value {
        json!({"layer": "Layer 1", "frame": 1, "pixels": [{"x": x, "y": 0, "color": "#000000"}]})
    }

    /// Runs a hub call on its own thread (as an MCP connection would).
    fn spawn_call(hub: &Hub, id: SessionId, tool: &'static str, args: Value) -> std::thread::JoinHandle<Result<Reply, String>> {
        let hub = hub.clone();
        std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(hub.call(id, tool, args)))
    }

    /// Pumps the engine until the call resolves (simulating UI frames 0.1 s apart).
    fn pump(engine: &mut Engine, doc: &mut Document, call: impl std::future::Future<Output = Result<Reply, String>>) -> Result<Reply, String> {
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let mut call = Box::pin(call);
        let mut t = 0.0;
        loop {
            engine.update(doc, t);
            t += 0.1;
            if let Some(r) = rt.block_on(async { tokio::select! { r = &mut call => Some(r), _ = std::future::ready(()) => None } }) {
                return r;
            }
            assert!(t < 100.0, "call never resolved");
        }
    }

    #[test]
    fn edits_replay_then_reply_and_belong_to_the_agent() {
        let (hub, mut engine, mut doc) = setup();
        let id = hub.open_session("Claude Code");
        let reply = pump(&mut engine, &mut doc, hub.call(id, "draw_pixels", draw(1))).unwrap();
        assert!(reply.text.contains("Drew 1"));
        assert_eq!(doc.history.entries()[0].owner, Owner::Agent(id));
        assert_eq!(engine.session(id).unwrap().name, "Claude Code");
    }

    #[test]
    fn reveal_hides_unshown_pixels_until_time_passes() {
        let (hub, mut engine, mut doc) = setup();
        let id = hub.open_session("a");
        let t = spawn_call(&hub, id, "draw_line", json!({"layer": "Layer 1", "frame": 1, "x0": 0, "y0": 0, "x1": 7, "y1": 0, "color": "#000000"}));
        while engine.reveal().is_none() {
            engine.update(&mut doc, 0.0);
        }
        let r = engine.reveal().unwrap();
        assert_eq!((r.pixels.len(), r.shown), (8, 0));
        assert_eq!(r.before.get(0, 0), Some(Rgba::TRANSPARENT));
        engine.update(&mut doc, 10.0);
        assert!(engine.reveal().is_none(), "finished after its duration");
        assert!(t.join().unwrap().is_ok());
    }

    #[test]
    fn paused_sessions_wait_but_can_read() {
        let (hub, mut engine, mut doc) = setup();
        let id = hub.open_session("a");
        engine.update(&mut doc, 0.0);
        engine.set_state(id, SessionState::Paused);
        let read = pump(&mut engine, &mut doc, hub.call(id, "get_document_info", json!({})));
        assert!(read.is_ok());
        let t = spawn_call(&hub, id, "draw_pixels", draw(0));
        while engine.queued() == 0 {
            engine.update(&mut doc, 0.0);
        }
        for i in 0..20 {
            engine.update(&mut doc, i as f64);
        }
        assert_eq!(engine.queued(), 1, "still waiting");
        assert!(doc.history.entries().is_empty(), "paused: nothing ran");
        engine.set_state(id, SessionState::Running);
        for i in 20..60 {
            engine.update(&mut doc, i as f64);
        }
        assert!(t.join().unwrap().is_ok());
        assert_eq!(doc.history.entries().len(), 1);
    }

    #[test]
    fn approve_mode_previews_then_accept_or_reject() {
        let (hub, mut engine, mut doc) = setup();
        let id = hub.open_session("a");
        engine.update(&mut doc, 0.0);
        engine.set_approve(id, true);
        let t = spawn_call(&hub, id, "draw_pixels", draw(3));
        while engine.approval().is_none() {
            engine.update(&mut doc, 0.0);
        }
        assert_eq!(engine.approval().unwrap().preview.get(3, 0), Some(Rgba::BLACK));
        assert!(doc.history.entries().is_empty(), "not applied before approval");
        engine.reject();
        assert!(t.join().unwrap().unwrap_err().contains("rejected"));

        let t = spawn_call(&hub, id, "draw_pixels", draw(4));
        while engine.approval().is_none() {
            engine.update(&mut doc, 0.0);
        }
        engine.accept(&mut doc, 0.0);
        engine.update(&mut doc, 100.0);
        assert!(t.join().unwrap().is_ok());
        assert_eq!(doc.history.entries().len(), 1);
    }

    #[test]
    fn stop_fails_pending_and_future_calls_and_undo_session_reverts() {
        let (hub, mut engine, mut doc) = setup();
        let id = hub.open_session("a");
        pump(&mut engine, &mut doc, hub.call(id, "draw_pixels", draw(2))).unwrap();
        engine.set_state(id, SessionState::Stopped);
        assert!(pump(&mut engine, &mut doc, hub.call(id, "draw_pixels", draw(5))).unwrap_err().contains("Stopped"));
        let report = engine.undo_session(&mut doc, id).unwrap();
        assert_eq!(report.pixels, 1);
        let l = doc.structure().layers[0].id;
        assert!(doc.sprite.cel_buffer(l, doc.frame_id(0).unwrap()).is_none_or(|b| b.is_empty()));
    }
}
