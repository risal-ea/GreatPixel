//! Dockable panel layout (egui_dock). Every panel is a tab that can be moved, split or floated,
//! and each workspace keeps its own arrangement.

use crate::{
    agents::Agents,
    agents_panel::{self, PanelAction},
    canvas::Canvas,
    chat_panel::{self, ChatAction},
    commands::Cmd,
    icons::Icons,
    panels,
    preview::Preview,
    state::EditorState,
    export_panel::ExportPanel,
    tiles_panel::TilesPanel,
    timeline::Timeline,
};
use egui_dock::{DockState, NodeIndex, TabViewer};
use gp_core::{Document, LayerId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Canvas,
    Palette,
    Layers,
    History,
    Timeline,
    Preview,
    Chat,
    Agents,
    Export,
    Tiles,
}

impl Tab {
    pub const OPTIONAL: [Tab; 9] = [Tab::Palette, Tab::Layers, Tab::History, Tab::Timeline, Tab::Preview, Tab::Tiles, Tab::Chat, Tab::Agents, Tab::Export];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Canvas => "Canvas",
            Tab::Palette => "Palette",
            Tab::Layers => "Layers",
            Tab::History => "History",
            Tab::Timeline => "Timeline",
            Tab::Preview => "Preview",
            Tab::Chat => "AI Chat",
            Tab::Agents => "Agents",
            Tab::Export => "Export",
            Tab::Tiles => "Tiles",
        }
    }
}

/// Bump when default layouts gain panels, so saved layouts from older versions are replaced once.
pub const LAYOUT_VERSION: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Workspace {
    Draw,
    Animate,
    Tiles,
    Export,
}

impl Workspace {
    pub const ALL: [Workspace; 4] = [Workspace::Draw, Workspace::Animate, Workspace::Tiles, Workspace::Export];

    pub fn name(self) -> &'static str {
        match self {
            Workspace::Draw => "Draw",
            Workspace::Animate => "Animate",
            Workspace::Tiles => "Tiles",
            Workspace::Export => "Export",
        }
    }

    pub fn storage_key(self) -> &'static str {
        match self {
            Workspace::Draw => "dock_draw",
            Workspace::Animate => "dock_animate",
            Workspace::Tiles => "dock_tiles",
            Workspace::Export => "dock_export",
        }
    }

    /// Default arrangement: canvas in the middle and a right column of tab groups (heights as
    /// fractions of the column); Animate adds the timeline below and a preview on top.
    pub fn default_layout(self) -> DockState<Tab> {
        if self == Workspace::Export {
            // Export settings + sheet preview on the left, the animation and canvas on the right.
            let mut dock = DockState::new(vec![Tab::Export]);
            let tree = dock.main_surface_mut();
            let [_, right] = tree.split_right(NodeIndex::root(), 0.55, vec![Tab::Preview]);
            tree.split_below(right, 0.5, vec![Tab::Canvas, Tab::Timeline]);
            return dock;
        }
        let column: Vec<(Vec<Tab>, f32)> = match self {
            Workspace::Draw => vec![(vec![Tab::Palette, Tab::Tiles], 0.25), (vec![Tab::Layers, Tab::History], 0.30), (vec![Tab::Chat, Tab::Agents], 0.45)],
            Workspace::Tiles => vec![(vec![Tab::Tiles], 0.45), (vec![Tab::Layers, Tab::Palette], 0.30), (vec![Tab::Chat, Tab::Agents], 0.25)],
            Workspace::Animate => vec![
                (vec![Tab::Preview], 0.28),
                (vec![Tab::Palette, Tab::Layers, Tab::History], 0.32),
                (vec![Tab::Chat, Tab::Agents], 0.40),
            ],
            Workspace::Export => unreachable!("handled above"),
        };
        let mut dock = DockState::new(vec![Tab::Canvas]);
        let tree = dock.main_surface_mut();
        let top = if self == Workspace::Animate { tree.split_below(NodeIndex::root(), 0.70, vec![Tab::Timeline])[0] } else { NodeIndex::root() };
        let [_, mut node] = tree.split_right(top, 0.74, column[0].0.clone());
        // Each split keeps the group above at its share of what remains.
        let mut remaining: f32 = column.iter().map(|(_, h)| h).sum();
        for pair in column.windows(2) {
            let (above, next) = (&pair[0], &pair[1]);
            node = tree.split_below(node, above.1 / remaining, next.0.clone())[1];
            remaining -= above.1;
        }
        dock
    }
}

pub struct Viewer<'a> {
    pub doc: &'a mut Document,
    pub st: &'a mut EditorState,
    pub canvas: &'a mut Canvas,
    pub timeline: &'a mut Timeline,
    pub preview: &'a mut Preview,
    pub agents: &'a mut Agents,
    /// Set when the Agents panel asks for something the app must do.
    pub agent_action: Option<PanelAction>,
    pub chat_action: Option<ChatAction>,
    pub export: &'a mut ExportPanel,
    pub tiles: &'a mut TilesPanel,
    /// The Export button was pressed.
    pub export_requested: bool,
    pub cmds: &'a mut Vec<Cmd>,
    pub icons: &'a Icons,
    pub renaming: &'a mut Option<(LayerId, String)>,
    pub canvas_bg: egui::Color32,
    pub error: Option<String>,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(("dock-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        match tab {
            Tab::Canvas => {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| panels::tool_options(ui, self.st));
                let overlay = self.agents.overlay(self.st.active_frame);
                let out = self.canvas.ui(ui, self.doc, self.st, self.canvas_bg, &overlay);
                if out.error.is_some() {
                    self.error = out.error;
                }
                self.cmds.extend(out.cmd);
            }
            Tab::Palette => panels::palette_panel(ui, self.doc, self.st, self.icons, self.cmds),
            Tab::Layers => panels::layers_panel(ui, self.doc, self.st, self.icons, self.cmds, self.renaming),
            Tab::History => panels::history_panel(ui, self.doc, &|id| self.agents.name(id).map_or_else(|| format!("Agent {id}"), str::to_owned)),
            Tab::Timeline => self.timeline.ui(ui, self.doc, self.st, self.icons, self.cmds),
            Tab::Preview => self.preview.ui(ui, self.doc, self.st, self.icons),
            Tab::Export => self.export_requested |= self.export.ui(ui, self.doc),
            Tab::Tiles => self.tiles.ui(ui, self.doc, self.st, self.cmds),
            Tab::Chat => {
                let a = &mut *self.agents;
                self.chat_action = chat_panel::ui(ui, &mut a.chat, &a.settings.ai, a.settings.ai_enabled, self.st.selection).or(self.chat_action.take());
            }
            Tab::Agents => {
                if let Some(a) = agents_panel::ui(ui, self.agents, self.icons, self.cmds) {
                    self.agent_action = Some(a);
                }
            }
        }
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        *tab != Tab::Canvas
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }
}
