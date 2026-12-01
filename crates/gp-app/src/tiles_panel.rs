//! Tiles panel: pick a tileset and the tile the brush places; every action is a `Cmd`.

use crate::{
    commands::Cmd,
    state::{EditorState, Tool},
    textures::{Checker, FULL_UV, upload},
    widgets::menu_items,
};
use egui::{RichText, Sense, Stroke, TextureHandle, Vec2};
use gp_core::Document;

const THUMB: f32 = 36.0;

#[derive(Default)]
pub struct TilesPanel {
    /// Tile thumbnails, rebuilt when the document changes.
    thumbs: Vec<TextureHandle>,
    thumbs_key: Option<(u64, gp_core::TilesetId)>,
    checker: Checker,
}

impl TilesPanel {
    pub fn ui(&mut self, ui: &mut egui::Ui, doc: &Document, st: &mut EditorState, cmds: &mut Vec<Cmd>) {
        let s = doc.structure();
        ui.horizontal(|ui| {
            let current = st.tileset.and_then(|t| s.tileset(t)).map_or("No tileset".to_owned(), |t| format!("{} ({}×{})", t.name, t.tile_w, t.tile_h));
            egui::ComboBox::from_id_salt("tileset").selected_text(current).show_ui(ui, |ui| {
                for t in &s.tilesets {
                    if ui.selectable_label(st.tileset == Some(t.id), &t.name).clicked() {
                        st.tileset = Some(t.id);
                        st.tile = 0;
                    }
                }
            });
            if ui.button("New…").clicked() {
                cmds.push(Cmd::NewTileset);
            }
            ui.menu_button("More", |ui| {
                menu_items(ui, &[Cmd::AddTilesFromSelection, Cmd::UpdateTileFromSelection, Cmd::MakeTileVariants, Cmd::NewTilemapLayer], cmds);
            });
        });
        let Some(ts) = st.tileset.and_then(|t| s.tileset(t)) else {
            ui.label(RichText::new("Create a tileset, then select a tile-sized area on the canvas and choose \"Add tiles from selection\". Draw with the Pencil on a tilemap layer to place tiles.").weak());
            return;
        };
        ui.horizontal(|ui| {
            if ui.button("Add from selection").on_hover_text("A larger selection is sliced into several tiles").clicked() {
                cmds.push(Cmd::AddTilesFromSelection);
            }
            if ui.button("New tilemap layer").clicked() {
                cmds.push(Cmd::NewTilemapLayer);
            }
        });
        if !doc.structure().layer_tileset(st.active_layer).is_some_and(|t| t.id == ts.id) {
            ui.label(RichText::new("Select a tilemap layer using this tileset to paint with tiles.").weak().small());
        }
        ui.separator();

        self.refresh_thumbs(ui.ctx(), doc, ts);
        let per_row = ((ui.available_width() + 4.0) / (THUMB + 4.0)).floor().max(1.0) as usize;
        egui::ScrollArea::vertical().id_salt("tiles").show(ui, |ui| {
            for (r, row) in self.thumbs.chunks(per_row).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for (i, tex) in row.iter().enumerate() {
                        let index = (r * per_row + i) as u32;
                        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(THUMB), Sense::click());
                        self.checker.paint(ui.ctx(), ui.painter(), rect);
                        ui.painter().image(tex.id(), rect, FULL_UV, egui::Color32::WHITE);
                        if index == st.tile {
                            ui.painter().rect_stroke(rect, 2.0, Stroke::new(2.0, ui.visuals().selection.stroke.color), egui::StrokeKind::Outside);
                        }
                        if resp.on_hover_text(format!("Tile {index}")).clicked() {
                            st.tile = index;
                            st.tool = Tool::Pencil;
                        }
                    }
                });
            }
        });
    }

    fn refresh_thumbs(&mut self, ctx: &egui::Context, doc: &Document, ts: &gp_core::Tileset) {
        let key = (doc.revision(), ts.id);
        if self.thumbs_key == Some(key) {
            return;
        }
        self.thumbs_key = Some(key);
        self.thumbs.truncate(ts.tiles.len());
        for i in 0..ts.tiles.len() {
            let Some(tile) = doc.sprite.tile(ts, i as u32) else { continue };
            let mut slot = self.thumbs.get(i).cloned();
            upload(ctx, &format!("tile-{i}"), tile, &mut slot);
            match self.thumbs.get_mut(i) {
                Some(t) => *t = slot.expect("uploaded"),
                None => self.thumbs.push(slot.expect("uploaded")),
            }
        }
    }
}
