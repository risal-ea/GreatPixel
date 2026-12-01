//! Application layer for AI agents: owns the live-session engine and the MCP server, and turns
//! engine state into plain overlay data for the views (so views never depend on gp-live types).

use crate::{
    chat::{AfterJob, AiSettings, Chat},
    commands::Cmd,
    error::Outcome,
    state::EditorState,
};
use egui::Color32;
use gp_core::{Document, PixelBuffer};
use gp_live::{Engine, Hub, SessionId, SessionState};
use gp_mcp::{ConnectionInfo, DEFAULT_PORT, McpServer};
use serde::{Deserialize, Serialize};

/// Persisted agent settings.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentSettings {
    /// Master switch: off hides every AI surface (manual-first).
    pub ai_enabled: bool,
    /// Local MCP server for external agents (off until the user enables it).
    pub server_enabled: bool,
    pub port: u16,
    pub token: String,
    /// Built-in chat provider settings.
    pub ai: AiSettings,
}

impl Default for AgentSettings {
    fn default() -> Self {
        Self { ai_enabled: true, server_enabled: false, port: DEFAULT_PORT, token: ConnectionInfo::new_token(), ai: AiSettings::default() }
    }
}

/// What the canvas draws for agents on the current frame.
pub struct Overlay<'a> {
    /// Pixels not yet replayed show their `before` color.
    pub reveal: Option<RevealView<'a>>,
    /// Pending edit preview awaiting Accept/Reject.
    pub ghost: Option<GhostView<'a>>,
    pub cursor: Option<((i32, i32), Color32, &'a str)>,
}

pub struct RevealView<'a> {
    /// Changes whenever the visible result changes (edit id, pixels shown).
    pub key: (u64, usize),
    pub before: &'a PixelBuffer,
    pub hidden: &'a [(i32, i32)],
}

pub struct GhostView<'a> {
    pub id: u64,
    pub image: &'a PixelBuffer,
    /// e.g. "Claude Code wants to draw_grid".
    pub label: String,
    pub color: Color32,
}

pub struct Agents {
    pub engine: Engine,
    hub: Hub,
    server: Option<McpServer>,
    pub settings: AgentSettings,
    pub server_error: Option<String>,
    pub chat: Chat,
    /// API key being typed in settings (never persisted).
    pub key_input: String,
}

pub fn color(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

impl Agents {
    pub fn new(ctx: &egui::Context, settings: AgentSettings) -> Self {
        let ctx = ctx.clone();
        let (hub, engine) = Engine::new(move || ctx.request_repaint());
        let mut a = Self { engine, hub, server: None, settings, server_error: None, chat: Chat::new(), key_input: String::new() };
        a.sync_server();
        a
    }

    pub fn server_running(&self) -> bool {
        self.server.is_some()
    }

    pub fn server_info(&self) -> Option<&ConnectionInfo> {
        self.server.as_ref().map(|s| &s.info)
    }

    /// Starts or stops the MCP server to match the settings.
    pub fn sync_server(&mut self) {
        let want = self.settings.ai_enabled && self.settings.server_enabled;
        let port_changed = self.server.as_ref().is_some_and(|s| s.info.port != self.settings.port && self.settings.port != 0);
        if !want || port_changed {
            self.server = None;
        }
        if want && self.server.is_none() {
            self.server_error = None;
            match McpServer::start(self.hub.clone(), self.settings.port, self.settings.token.clone()) {
                Ok(mut s) => {
                    if let Err(e) = s.publish() {
                        self.server_error = Some(format!("Server running, but the connection file could not be written: {e}"));
                    }
                    self.server = Some(s);
                }
                Err(e) => {
                    self.server_error = Some(format!("Could not start the agent server: {e}"));
                    self.settings.server_enabled = false;
                }
            }
        }
    }

    pub fn regenerate_token(&mut self) {
        self.settings.token = ConnectionInfo::new_token();
        self.server = None;
        self.sync_server();
    }

    /// Advances sessions and the chat; returns true while agents need repaints.
    pub fn update(&mut self, doc: &mut Document, st: &mut EditorState, now: f64) -> bool {
        let up = self.engine.update(doc, now);
        if let Some(after) = self.chat.poll() {
            self.tidy(doc, &after);
        }
        // A chat session the user stopped can't take more calls; the next message opens a new one.
        if self.chat.session().and_then(|id| self.engine.session(id)).is_some_and(|s| s.state == SessionState::Stopped) {
            self.chat.drop_session();
        }
        if let Some(f) = up.follow_frame {
            st.active_frame = f;
        }
        st.agent_marker = self
            .engine
            .reveal()
            .map(|r| (r.frame, r.session))
            .or(self.engine.approval().map(|a| (a.frame, a.session)))
            .and_then(|(f, s)| self.engine.session(s).map(|s| (f, s.color)));
        if up.busy {
            st.clamp_to(doc);
        }
        up.busy || self.chat.is_running()
    }

    /// Sends a chat message; `context` describes what the user is looking at.
    pub fn send_chat(&mut self, text: String, context: String, after: Option<AfterJob>) -> Outcome {
        self.chat.send(&self.hub, &self.settings.ai, text, context, after).map_err(crate::error::AppError::Message)?;
        Ok(None)
    }

    /// After an AI in-between: clear stray pixels on the generated frames, owned by the chat session
    /// so "Undo session" removes it too.
    fn tidy(&mut self, doc: &mut Document, after: &AfterJob) {
        let owner = self.chat.session().map_or(gp_core::Owner::User, gp_core::Owner::Agent);
        doc.begin(owner, "Remove stray pixels");
        for f in after.frames.clone() {
            let Ok(frame) = doc.frame_id(f) else { continue };
            for &l in &after.layers {
                let _ = doc.transform_cel(owner, "Remove stray pixels", l, frame, None, gp_core::transform::remove_stray_pixels);
            }
        }
        doc.commit();
    }

    pub fn overlay(&self, frame: usize) -> Overlay<'_> {
        let e = &self.engine;
        let reveal = e
            .reveal()
            .filter(|r| r.frame == frame)
            .map(|r| RevealView { key: (r.id, r.shown), before: &r.before, hidden: &r.pixels[r.shown..] });
        let ghost = e.approval().filter(|a| a.frame == frame).map(|a| {
            let s = e.session(a.session);
            GhostView {
                id: a.id,
                image: &a.preview,
                label: format!("{} wants to run {}", s.map_or("Agent", |s| s.name.as_str()), a.tool),
                color: s.map_or(Color32::WHITE, |s| color(s.color)),
            }
        });
        let cursor = e.cursor().filter(|_| e.reveal().is_some_and(|r| r.frame == frame)).and_then(|(id, p)| {
            let s = e.session(id)?;
            Some((p, color(s.color), s.name.as_str()))
        });
        Overlay { reveal, ghost, cursor }
    }

    /// Display name for history entries.
    pub fn name(&self, id: SessionId) -> Option<&str> {
        self.engine.session(id).map(|s| s.name.as_str())
    }

    /// Commands that control agents. `None` if `cmd` isn't one of them.
    pub fn run(&mut self, cmd: Cmd, doc: &mut Document, now: f64) -> Option<Outcome> {
        Some(match cmd {
            Cmd::AcceptAgentEdit => {
                self.engine.accept(doc, now);
                Ok(None)
            }
            Cmd::RejectAgentEdit => {
                self.engine.reject();
                Ok(None)
            }
            Cmd::PauseAllAgents => {
                self.engine.set_all(SessionState::Paused);
                Ok(Some("All agents paused".into()))
            }
            Cmd::ResumeAllAgents => {
                self.engine.set_all(SessionState::Running);
                Ok(None)
            }
            Cmd::ToggleAgentServer => {
                self.settings.server_enabled = !self.settings.server_enabled;
                self.sync_server();
                let msg = match (&self.server_error, self.server_info()) {
                    (Some(e), _) => e.clone(),
                    (None, Some(i)) => format!("Agent server on 127.0.0.1:{}", i.port),
                    (None, None) => "Agent server off".into(),
                };
                Ok(Some(msg))
            }
            _ => return None,
        })
    }

    /// Undo everything a session did; reports what happened.
    pub fn undo_session(&mut self, doc: &mut Document, id: SessionId) -> Outcome {
        let Some(r) = self.engine.undo_session(doc, id) else { return Ok(None) };
        let kept = if r.skipped > 0 { format!(" ({} structural change(s) kept because you edited after them)", r.skipped) } else { String::new() };
        Ok(Some(format!("Reverted {} pixel(s) and {} structural change(s){kept}", r.pixels, r.structural)))
    }
}

#[cfg(test)]
mod tests {
    use crate::{commands::Cmd, state::Tool};

    /// Manual-first parity (CLAUDE.md rule 3): the user-facing control for each agent tool.
    enum Manual {
        Cmd(Cmd),
        Panel(&'static str),
    }

    fn manual_equivalent(tool: &str) -> Option<Manual> {
        use Manual::{Cmd as C, Panel};
        Some(match tool {
            "get_document_info" | "read_pixels" | "view_canvas" => Panel("visible in the editor"),
            "draw_grid" | "draw_pixels" => C(Cmd::Tool(Tool::Pencil)),
            "draw_line" => C(Cmd::Tool(Tool::Line)),
            "draw_rect" => C(Cmd::Tool(Tool::Rect)),
            "draw_ellipse" => C(Cmd::Tool(Tool::Ellipse)),
            "fill" => C(Cmd::Tool(Tool::Fill)),
            "replace_color" => C(Cmd::ReplaceColor),
            "transform" => C(Cmd::FlipH),
            "add_outline" => C(Cmd::Outline),
            "clear_cel" => C(Cmd::ClearCel),
            "add_layer" => C(Cmd::AddLayer),
            "set_layer" => C(Cmd::RenameLayer),
            "add_frames" => C(Cmd::NewFrame),
            "delete_frames" => C(Cmd::DeleteFrame),
            "set_frame_duration" => Panel("Timeline frame duration field"),
            "create_tag" => C(Cmd::NewTag),
            "set_palette" => C(Cmd::LoadPalette),
            "add_palette_colors" => C(Cmd::AddFgToPalette),
            "generate_inbetweens" => C(Cmd::InBetween),
            "create_tileset" => C(Cmd::NewTileset),
            "add_tiles" => C(Cmd::AddTilesFromSelection),
            "make_tileset_variants" => C(Cmd::MakeTileVariants),
            "add_tilemap_layer" => C(Cmd::NewTilemapLayer),
            "place_tiles" => Panel("Tile brush: Pencil/Eraser/Fill on a tilemap layer"),
            _ => return None,
        })
    }

    #[test]
    fn every_agent_tool_has_a_manual_equivalent() {
        let all = Cmd::all();
        for spec in gp_tools::specs() {
            match manual_equivalent(spec.name) {
                Some(Manual::Cmd(c)) => assert!(all.contains(&c), "{c:?} is not a registered command"),
                Some(Manual::Panel(where_)) => assert!(!where_.is_empty()),
                None => panic!("agent tool `{}` has no manual control", spec.name),
            }
        }
    }
}
