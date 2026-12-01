//! Dockable panel layout (egui_dock). Every panel is a tab that can be moved, split or floated,
//! and each workspace keeps its own arrangement.

use crate::{
    agents::Agents,
    agents_panel::{self, PanelAction},
    canvas::Canvas,
    commands::Cmd,
    icons::Icons,
    panels,
    preview::Preview,
    state::EditorState,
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
    Agents,
}

impl Tab {
    pub const OPTIONAL: [Tab; 6] = [Tab::Palette, Tab::Layers, Tab::History, Tab::Timeline, Tab::Preview, Tab::Agents];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Canvas => "Canvas",
            Tab::Palette => "Palette",
            Tab::Layers => "Layers",
            Tab::History => "History",
            Tab::Timeline => "Timeline",
            Tab::Preview => "Preview",
            Tab::Agents => "Agents",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Workspace {
    Draw,
    Animate,
}

impl Workspace {
    pub const ALL: [Workspace; 2] = [Workspace::Draw, Workspace::Animate];

    pub fn name(self) -> &'static str {
        match self {
            Workspace::Draw => "Draw",
            Workspace::Animate => "Animate",
        }
    }

    pub fn storage_key(self) -> &'static str {
        match self {
            Workspace::Draw => "dock_draw",
            Workspace::Animate => "dock_animate",
        }
    }

    /// Default arrangement: canvas in the middle, palette and layers on the right;
    /// Animate adds the timeline below and a preview above the palette.
    pub fn default_layout(self) -> DockState<Tab> {
        let mut dock = DockState::new(vec![Tab::Canvas]);
        let tree = dock.main_surface_mut();
        let top = match self {
            Workspace::Draw => NodeIndex::root(),
            Workspace::Animate => tree.split_below(NodeIndex::root(), 0.70, vec![Tab::Timeline])[0],
        };
        let [_, mut right] = tree.split_right(top, 0.78, vec![Tab::Palette]);
        if self == Workspace::Animate {
            right = tree.split_above(right, 0.62, vec![Tab::Preview])[0];
        }
        tree.split_below(right, 0.42, vec![Tab::Layers, Tab::History, Tab::Agents]);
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
