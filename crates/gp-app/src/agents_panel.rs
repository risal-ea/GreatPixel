//! Agents panel (live sessions and their controls) and the "Connect an agent" settings section.

use crate::{
    agents::{Agents, color},
    commands::Cmd,
    error::Outcome,
    icons::{Icon, Icons},
    widgets::status_dot,
};
use egui::{RichText, Stroke};
use gp_core::Document;
use gp_live::{SessionState, Speed};

/// Session-level actions, applied by the app after the panel draws.
pub enum PanelAction {
    UndoSession(gp_live::SessionId),
    OpenConnectSettings,
}

pub fn ui(ui: &mut egui::Ui, agents: &mut Agents, icons: &Icons, cmds: &mut Vec<Cmd>) -> Option<PanelAction> {
    if !agents.settings.ai_enabled {
        ui.label(RichText::new("AI features are off. Turn them on in Settings → Agents.").weak());
        return None;
    }
    let mut action = None;
    ui.horizontal(|ui| {
        let (dot, text) = match agents.server_info() {
            Some(i) => (egui::Color32::from_rgb(0, 158, 115), format!("Server on · port {}", i.port)),
            None => (ui.visuals().weak_text_color(), "Server off".to_owned()),
        };
        status_dot(ui, dot);
        ui.label(text);
        if ui.small_button(if agents.server_running() { "Turn off" } else { "Turn on" }).clicked() {
            cmds.push(Cmd::ToggleAgentServer);
        }
        if ui.small_button("Connect an agent…").clicked() {
            action = Some(PanelAction::OpenConnectSettings);
        }
    });
    if let Some(e) = &agents.server_error {
        ui.colored_label(ui.visuals().warn_fg_color, e);
    }
    ui.horizontal(|ui| {
        ui.label("Playback");
        for s in Speed::ALL {
            ui.selectable_value(&mut agents.engine.speed, s, s.name());
        }
        ui.checkbox(&mut agents.engine.follow, "Follow").on_hover_text("Jump to the frame an agent is editing");
    });
    ui.horizontal(|ui| {
        if ui.button("Pause all").clicked() {
            cmds.push(Cmd::PauseAllAgents);
        }
        if ui.button("Resume all").clicked() {
            cmds.push(Cmd::ResumeAllAgents);
        }
        if agents.engine.sessions.iter().any(|s| !s.connected) && ui.button("Clear disconnected").clicked() {
            agents.engine.forget_disconnected();
        }
    });
    ui.separator();

    if agents.engine.sessions.is_empty() {
        ui.label(RichText::new("No agents yet. Turn the server on, then connect Claude Code, Claude Desktop, Cursor or any MCP client.").weak());
    }
    let sessions = agents.engine.sessions.clone();
    egui::ScrollArea::vertical().id_salt("agents").show(ui, |ui| {
        for s in sessions {
            let c = color(s.color);
            egui::Frame::group(ui.style()).stroke(Stroke::new(1.0, c.gamma_multiply(0.7))).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    status_dot(ui, c);
                    ui.label(RichText::new(&s.name).strong());
                    let state = if s.connected { format!("{:?}", s.state) } else { "Disconnected".into() };
                    ui.label(RichText::new(format!("{state} · {} calls", s.calls)).weak().small());
                });
                ui.label(RichText::new(&s.activity).small());
                ui.horizontal(|ui| {
                    let e = &mut agents.engine;
                    let running = s.state == SessionState::Running;
                    if s.state != SessionState::Stopped {
                        let (icon, tip, next) = if running {
                            (Icon::Pause, "Pause: the agent waits until you resume", SessionState::Paused)
                        } else {
                            (Icon::Play, "Resume", SessionState::Running)
                        };
                        if icons.button(ui, icon, tip).clicked() {
                            e.set_state(s.id, next);
                        }
                        if running && ui.small_button("Take over").on_hover_text("Pause the agent and keep editing by hand").clicked() {
                            e.set_state(s.id, SessionState::Paused);
                        }
                        if ui.small_button("Stop").on_hover_text("End this session; the agent is told to stop").clicked() {
                            e.set_state(s.id, SessionState::Stopped);
                        }
                    }
                    let mut approve = s.approve;
                    if ui.checkbox(&mut approve, "Approve each edit").changed() {
                        e.set_approve(s.id, approve);
                    }
                    if ui.small_button("Undo session").on_hover_text("Revert everything this agent did (your later edits are kept)").clicked() {
                        action = Some(PanelAction::UndoSession(s.id));
                    }
                });
            });
            ui.add_space(4.0);
        }
    });
    action
}

/// Applies a panel action that needs the document.
pub fn apply(action: &PanelAction, agents: &mut Agents, doc: &mut Document) -> Outcome {
    match action {
        PanelAction::UndoSession(id) => agents.undo_session(doc, *id),
        PanelAction::OpenConnectSettings => Ok(None),
    }
}

/// Settings section: master AI switch, server toggle, token and copy-paste setup snippets.
pub fn connect_section(ui: &mut egui::Ui, agents: &mut Agents) {
    let mut changed = ui.checkbox(&mut agents.settings.ai_enabled, "Enable AI features").on_hover_text("Off: every AI panel and the agent server are hidden").changed();
    ui.add_enabled_ui(agents.settings.ai_enabled, |ui| {
        changed |= ui.checkbox(&mut agents.settings.server_enabled, "Allow agents to connect (local MCP server, this computer only)").changed();
        ui.horizontal(|ui| {
            ui.label("Port");
            changed |= ui.add(egui::DragValue::new(&mut agents.settings.port).range(1024..=65535)).lost_focus();
        });
        ui.horizontal(|ui| {
            ui.label("Token");
            ui.label(RichText::new(mask(&agents.settings.token)).monospace());
            if ui.small_button("Copy").clicked() {
                ui.ctx().copy_text(agents.settings.token.clone());
            }
            if ui.small_button("Regenerate").on_hover_text("Disconnects agents using the old token").clicked() {
                agents.regenerate_token();
            }
        });
        if let Some(e) = &agents.server_error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        ui.add_space(6.0);
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "greatpixel".into());
        let port = agents.server_info().map_or(agents.settings.port, |i| i.port);
        let token = &agents.settings.token;
        snippet(ui, "Claude Code (recommended: starts GreatPixel if needed)", &format!("claude mcp add greatpixel -- \"{exe}\" mcp"));
        snippet(ui, "Claude Code over HTTP", &format!("claude mcp add --transport http greatpixel http://127.0.0.1:{port}/mcp --header \"Authorization: Bearer {token}\""));
        snippet(ui, "Claude Desktop / Cursor (mcpServers JSON)", &format!("{{\"mcpServers\": {{\"greatpixel\": {{\"command\": {}, \"args\": [\"mcp\"]}}}}}}", serde_json::to_string(&exe).unwrap_or_default()));
    });
    if changed {
        agents.sync_server();
    }
}

fn snippet(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.label(RichText::new(title).small().strong());
    ui.horizontal(|ui| {
        let mut t = text.to_owned();
        ui.add(egui::TextEdit::singleline(&mut t).font(egui::TextStyle::Monospace).desired_width(ui.available_width() - 60.0));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(text.to_owned());
        }
    });
}

fn mask(token: &str) -> String {
    format!("{}…{}", &token[..4.min(token.len())], &token[token.len().saturating_sub(4)..])
}
