//! Dockable panel layout (egui_dock). Every panel is a tab that can be moved, split or floated.

use crate::{canvas::Canvas, commands::Cmd, icons::Icons, panels, state::EditorState};
use egui_dock::{DockState, NodeIndex, TabViewer};
use gp_core::{Document, LayerId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    Canvas,
    Palette,
    Layers,
    History,
}

impl Tab {
    pub fn title(self) -> &'static str {
        match self {
            Tab::Canvas => "Canvas",
            Tab::Palette => "Palette",
            Tab::Layers => "Layers",
            Tab::History => "History",
        }
    }
}

/// The "Draw" workspace: canvas in the middle, palette and layers on the right.
pub fn draw_workspace() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Canvas]);
    let tree = dock.main_surface_mut();
    let [_, right] = tree.split_right(NodeIndex::root(), 0.78, vec![Tab::Palette]);
    tree.split_below(right, 0.42, vec![Tab::Layers, Tab::History]);
    dock
}

pub struct Viewer<'a> {
    pub doc: &'a mut Document,
    pub st: &'a mut EditorState,
    pub canvas: &'a mut Canvas,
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
                let out = self.canvas.ui(ui, self.doc, self.st, self.canvas_bg);
                if out.error.is_some() {
                    self.error = out.error;
                }
            }
            Tab::Palette => panels::palette_panel(ui, self.doc, self.st, self.icons, self.cmds),
            Tab::Layers => panels::layers_panel(ui, self.doc, self.st, self.icons, self.cmds, self.renaming),
            Tab::History => panels::history_panel(ui, self.doc),
        }
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        *tab != Tab::Canvas
    }

    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }
}
